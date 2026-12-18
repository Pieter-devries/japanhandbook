use clap::{Parser, Subcommand};
use japanhandbook::citations::validate_citations_slice;
use japanhandbook::client::local_matcher::{match_guides_locally, LocalHouseholdProfile};
use japanhandbook::client::vault_crypto::{
    decrypt_vault_document, decrypt_vault_json, derive_vault_key, encrypt_vault_document,
    encrypt_vault_json,
};
use japanhandbook::config::Config;
use japanhandbook::crypto::zeroize_bytes;
use japanhandbook::db::Db;
use japanhandbook::http_client::{http_json, http_request};
use japanhandbook::models::Guide;
use japanhandbook::seeds::all_kanto_guides;
use japanhandbook::services::{auth, guides};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Parser)]
#[command(
    name = "japanhandbook",
    version,
    about = "JapanHandbook CLI — AI-agent corpus, calculators, ward hubs, counter packets, local matching, and zero-knowledge vault client"
)]
struct Cli {
    /// Base URL of a running JapanHandbook server (env: JAPANHANDBOOK_URL / JLG_URL, default: http://127.0.0.1:3000)
    #[arg(long, env = "JAPANHANDBOOK_URL", global = true)]
    url: Option<String>,

    /// Data directory for local DB / maintenance commands
    #[arg(long, env = "DATA_DIR", default_value = "./data", global = true)]
    data_dir: PathBuf,

    /// Personal API key (jh_pat_...) or session token (env: JAPANHANDBOOK_API_KEY / JLG_API_KEY)
    #[arg(long, env = "JAPANHANDBOOK_API_KEY", global = true)]
    api_key: Option<String>,

    /// Read personal API key (one line) from stdin instead of passing --api-key on argv
    #[arg(long, global = true)]
    api_key_stdin: bool,

    #[command(subcommand)]
    command: Commands,
}

struct ZeroizingSecret(String);

impl ZeroizingSecret {
    fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for ZeroizingSecret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        zeroize_bytes(&mut bytes);
    }
}

struct ResolvedCli {
    url: String,
    data_dir: PathBuf,
    api_key: Option<ZeroizingSecret>,
}

fn argv_has_flag(flag: &str) -> bool {
    let prefix = format!("{flag}=");
    std::env::args_os().any(|a| {
        let s = a.to_string_lossy();
        s == flag || s.starts_with(&prefix)
    })
}

fn resolve_env_opt(explicit: Option<String>, legacy_env: &str) -> Option<String> {
    explicit
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            std::env::var(legacy_env)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
}

fn read_secret_line_from_stdin(label: &str) -> Result<ZeroizingSecret, String> {
    let mut line = String::new();
    let n = std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| format!("Failed reading {label} from stdin: {e}"))?;
    if n == 0 {
        return Err(format!("Expected {label} on stdin, got EOF"));
    }
    while line.ends_with(['\n', '\r']) {
        line.pop();
    }
    let trimmed = line.trim().to_string();
    let mut raw_bytes = line.into_bytes();
    zeroize_bytes(&mut raw_bytes);
    if trimmed.is_empty() {
        return Err(format!("{label} read from stdin cannot be empty"));
    }
    Ok(ZeroizingSecret(trimmed))
}

struct SttyEchoGuard;

impl Drop for SttyEchoGuard {
    fn drop(&mut self) {
        let _ = Command::new("stty")
            .arg("echo")
            .stdin(Stdio::inherit())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn prompt_hidden_passphrase_tty() -> Result<ZeroizingSecret, String> {
    let status = Command::new("stty")
        .arg("-echo")
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Failed disabling terminal echo via stty: {e}"))?;
    if !status.success() {
        return Err(
            "Unable to disable terminal echo; set JAPANHANDBOOK_VAULT_PASSPHRASE or use --passphrase-stdin"
                .to_string(),
        );
    }
    let _guard = SttyEchoGuard;
    let mut err = std::io::stderr();
    let _ = err.write_all(b"Vault passphrase: ");
    let _ = err.flush();
    let secret = read_secret_line_from_stdin("vault passphrase")?;
    let _ = err.write_all(b"\n");
    let _ = err.flush();
    Ok(secret)
}

fn resolve_vault_passphrase(
    explicit: Option<String>,
    passphrase_stdin: bool,
) -> Result<ZeroizingSecret, String> {
    if passphrase_stdin {
        return read_secret_line_from_stdin("vault passphrase");
    }
    if argv_has_flag("--passphrase") {
        eprintln!(
            "Warning: passing --passphrase on the command line exposes secrets in process listings; prefer --passphrase-stdin, interactive prompt, or JAPANHANDBOOK_VAULT_PASSPHRASE."
        );
    }
    if let Some(p) = resolve_env_opt(explicit, "JLG_VAULT_PASSPHRASE") {
        return Ok(ZeroizingSecret(p));
    }
    if std::io::stdin().is_terminal() {
        return prompt_hidden_passphrase_tty();
    }
    Err(
        "Provide --passphrase-stdin, set JAPANHANDBOOK_VAULT_PASSPHRASE, or run interactively in a TTY"
            .to_string(),
    )
}

#[derive(Subcommand)]
enum Commands {
    /// Create or promote a maintainer account directly in SQLite (required for PR merges)
    BootstrapMaintainer {
        #[arg(long)]
        email: String,
        #[arg(long)]
        password: String,
        #[arg(long)]
        display_name: Option<String>,
    },
    /// Idempotently sync embedded Kanto seed guides into the SQLite database
    SyncGuides,
    /// Audit all guides for valid authoritative primary citations, uniqueness, and freshness
    AuditCitations {
        /// Fail if any guide's last_verified_at is older than YYYY-MM-DD
        #[arg(long)]
        min_verified_date: Option<String>,
    },
    /// Export the entire public knowledge base as static Markdown, JSON, llms.txt, llms-full.txt & openapi.json
    ExportCorpus {
        #[arg(long)]
        out: PathBuf,
    },
    /// Fetch /llms.txt or /llms-full.txt from a running server
    Llms {
        #[arg(long)]
        full: bool,
    },
    /// Fetch public taxonomy and knowledge-base stats
    Taxonomy,
    /// Public guide lookup commands
    Guides {
        #[command(subcommand)]
        action: GuidesCmd,
    },
    /// Information Request Queue commands
    Requests {
        #[command(subcommand)]
        action: RequestsCmd,
    },
    /// Zero-knowledge client-side encrypted vault commands
    Vault {
        #[command(subcommand)]
        action: VaultCmd,
    },
    /// Run 100% local client-side guide matching against a household profile JSON (zero PII sent to server)
    Match {
        #[arg(long)]
        profile_json: String,
    },
    /// Run intent-aware, typo-correcting bilingual search against a running server
    Search {
        query: String,
        #[arg(long, default_value_t = 8)]
        limit: usize,
    },
    /// Run the "Am I Being Scammed?" red-flag analyzer via JSON payload against a running server
    ScamCheck {
        #[arg(long)]
        payload_json: String,
    },
    /// Fetch copyable Japanese consumer objection and cooling-off notice templates
    ScamTemplates,
    /// Kanto Ward/City Hub lookup commands
    Areas {
        #[command(subcommand)]
        action: AreasCmd,
    },
    /// Printable City Hall Counter Visit Packet lookup commands
    Packets {
        #[command(subcommand)]
        action: PacketsCmd,
    },
    /// Interactive civic calculators and checkers (PR points, tax residency, move-out, loan finder, take-home, furusato, move-in, mail decoder, medicine checker, form helper)
    Tools {
        #[command(subcommand)]
        action: ToolsCmd,
    },
    /// Search and filter all 463 Japanese civic phrasebook flashcards
    Phrases {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        category: Option<String>,
    },
    /// List Japanese resident civic deadlines or download RFC 5545 .ics calendar feed
    Calendar {
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        ics: bool,
        #[arg(long)]
        year: Option<i32>,
        #[arg(long)]
        event_id: Option<String>,
        #[arg(long)]
        date: Option<String>,
    },
    /// Build a personalized resident checklist from a household profile JSON
    Checklist {
        #[arg(long)]
        profile_json: String,
    },
}

#[derive(Subcommand)]
enum AreasCmd {
    /// List Kanto Ward/City Hubs (optionally filtered by prefecture)
    List {
        #[arg(long)]
        prefecture: Option<String>,
    },
    /// Get a single Kanto Ward/City Hub by slug
    Get { slug: String },
    /// Compare 2-4 (or all) Kanto Ward/City Hubs side-by-side
    Compare {
        #[arg(long, value_delimiter = ',')]
        slugs: Vec<String>,
    },
}

#[derive(Subcommand)]
enum PacketsCmd {
    /// List all printable City Hall Counter Visit Packets
    List,
    /// Get a single Counter Visit Packet by slug
    Get { slug: String },
}

#[derive(Subcommand)]
enum ToolsCmd {
    /// List all available civic calculators and checkers
    List,
    /// Calculate Highly Skilled Professional (HSP) points and PR eligibility
    PrPoints {
        #[arg(long)]
        payload_json: String,
    },
    /// Check 5-year tax residency, overseas asset reporting, and Exit Tax
    TaxResidency {
        #[arg(long)]
        payload_json: String,
    },
    /// Estimate fair rental move-out charges with 6-year wallpaper depreciation
    MoveoutCost {
        #[arg(long)]
        payload_json: String,
    },
    /// Compare foreigner-eligible Japan loans (house, solar/reform, car, education, business) and amortization math
    LoanFinder {
        #[arg(long)]
        payload_json: String,
    },
    /// Estimate FY2025/FY2026 take-home pay, social insurance, Year-2 Resident Tax, and Furusato Nozei caps
    TakeHome {
        #[arg(long)]
        payload_json: String,
    },
    /// Calculate FY2025/FY2026 Furusato Nozei caps (Quick or Gensen Slip), remaining room, and One-Stop eligibility
    Furusato {
        #[arg(long)]
        payload_json: String,
    },
    /// Estimate apartment move-in upfront cash, Art. 46 brokerage caps, and UR savings
    MoveinCost {
        #[arg(long)]
        payload_json: String,
    },
    /// Decode Japanese municipal letters, tax bills, and missed delivery slips
    MailDecoder {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        urgency: Option<String>,
        #[arg(long)]
        doc: Option<String>,
    },
    /// Check overseas prescription & OTC medications against Japan MHLW NCD & Yunyu Kakunin-sho rules
    MedicineChecker {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        verdict: Option<String>,
        #[arg(long)]
        med: Option<String>,
    },
    /// Convert Western/Wareki eras and browse annotated Japanese paper-form field guides
    FormHelper {
        #[arg(long)]
        western_year: Option<i32>,
        #[arg(long)]
        month: Option<u32>,
        #[arg(long)]
        day: Option<u32>,
        #[arg(long)]
        era: Option<String>,
        #[arg(long)]
        era_year: Option<i32>,
        #[arg(long)]
        form: Option<String>,
    },
}

#[derive(Subcommand)]
enum GuidesCmd {
    List {
        #[arg(long)]
        region: Option<String>,
        #[arg(long)]
        prefecture: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        topic: Option<String>,
        #[arg(long)]
        q: Option<String>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Get {
        slug: String,
        #[arg(long, default_value = "md")]
        format: String,
    },
}

#[derive(Subcommand)]
enum RequestsCmd {
    List {
        #[arg(long)]
        status: Option<String>,
        #[arg(long, default_value = "votes")]
        sort: String,
    },
    Create {
        #[arg(long)]
        title: String,
        #[arg(long)]
        question: String,
        #[arg(long, default_value = "kanto")]
        region: String,
        #[arg(long)]
        prefecture: Option<String>,
        #[arg(long)]
        municipality: Option<String>,
        #[arg(long)]
        topic: Option<String>,
    },
}

#[derive(Subcommand)]
enum VaultCmd {
    PutItem {
        #[arg(long, default_value = "profile_note")]
        kind: String,
        #[arg(long)]
        json: String,
        #[arg(long, env = "JAPANHANDBOOK_VAULT_PASSPHRASE")]
        passphrase: Option<String>,
        #[arg(long)]
        passphrase_stdin: bool,
    },
    GetItem {
        id: String,
        #[arg(long, env = "JAPANHANDBOOK_VAULT_PASSPHRASE")]
        passphrase: Option<String>,
        #[arg(long)]
        passphrase_stdin: bool,
    },
    PutDoc {
        #[arg(long, default_value = "other")]
        kind: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long, default_value = "application/octet-stream")]
        mime: String,
        #[arg(long, default_value = "")]
        notes: String,
        #[arg(long, env = "JAPANHANDBOOK_VAULT_PASSPHRASE")]
        passphrase: Option<String>,
        #[arg(long)]
        passphrase_stdin: bool,
    },
    GetDoc {
        id: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, env = "JAPANHANDBOOK_VAULT_PASSPHRASE")]
        passphrase: Option<String>,
        #[arg(long)]
        passphrase_stdin: bool,
    },
}

fn open_local_db(data_dir: &Path) -> Result<Db, String> {
    let cfg = Config {
        data_dir: data_dir.to_path_buf(),
        ..Default::default()
    };
    let db = Db::open(&cfg.db_path()).map_err(|e| e.to_string())?;
    db.migrate().map_err(|e| e.to_string())?;
    Ok(db)
}

fn validate_path_segment<'a>(seg: &'a str, label: &str) -> Result<&'a str, String> {
    let trimmed = seg.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(format!("Invalid {label}: {seg:?}"));
    }
    Ok(trimmed)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(format!("Refusing to overwrite symlink {}", path.display()));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("Failed opening {}: {e}", path.display()))?;
        file.write_all(bytes)
            .map_err(|e| format!("Failed writing {}: {e}", path.display()))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("Failed securing {}: {e}", path.display()))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = Write::by_ref;
        fs::write(path, bytes).map_err(|e| format!("Failed writing {}: {e}", path.display()))
    }
}

fn url_encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn build_query_path(base: &str, params: &[(&str, Option<&str>)]) -> String {
    let encoded: Vec<String> = params
        .iter()
        .filter_map(|(k, v)| {
            v.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|val| format!("{}={}", url_encode_query(k), url_encode_query(val)))
        })
        .collect();
    if encoded.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", encoded.join("&"))
    }
}

fn print_pretty_json(val: &Value) -> Result<(), String> {
    let out =
        serde_json::to_string_pretty(val).map_err(|e| format!("Failed formatting JSON: {e}"))?;
    println!("{out}");
    Ok(())
}

fn get_and_print_json(base_url: &str, path: &str) -> Result<(), String> {
    let resp = http_request(base_url, "GET", path, &[], None)?;
    if resp.status != 200 {
        return Err(format!("HTTP {}: {}", resp.status, resp.text()));
    }
    print_pretty_json(&resp.json()?)
}

fn post_json_and_print(
    base_url: &str,
    path: &str,
    raw_json: &str,
    label: &str,
) -> Result<(), String> {
    let payload: Value =
        serde_json::from_str(raw_json).map_err(|e| format!("Invalid {label} JSON: {e}"))?;
    let resp = http_json(base_url, "POST", path, &[], Some(&payload))?;
    if resp.status != 200 {
        return Err(format!("HTTP {}: {}", resp.status, resp.text()));
    }
    print_pretty_json(&resp.json()?)
}

fn run() -> Result<(), String> {
    let raw_cli = Cli::parse();
    let command = raw_cli.command;
    let api_key = if raw_cli.api_key_stdin {
        Some(read_secret_line_from_stdin("API key")?)
    } else {
        if argv_has_flag("--api-key") {
            eprintln!(
                "Warning: passing --api-key on the command line exposes secrets in process listings; prefer --api-key-stdin or JAPANHANDBOOK_API_KEY."
            );
        }
        resolve_env_opt(raw_cli.api_key, "JLG_API_KEY").map(ZeroizingSecret)
    };
    let cli = ResolvedCli {
        url: resolve_env_opt(raw_cli.url, "JLG_URL")
            .unwrap_or_else(|| "http://127.0.0.1:3000".to_string()),
        data_dir: raw_cli.data_dir,
        api_key,
    };

    match command {
        Commands::BootstrapMaintainer {
            email,
            password,
            display_name,
        } => {
            let db = open_local_db(&cli.data_dir)?;
            let user = auth::bootstrap_maintainer(&db, &email, &password, display_name.as_deref())
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&user).unwrap());
        }
        Commands::SyncGuides => {
            let db = open_local_db(&cli.data_dir)?;
            let seeds = all_kanto_guides();
            let inserted = db.seed_guides(&seeds).map_err(|e| e.to_string())?;
            let all = guides::list_all_guides(&db).map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "embedded_total": seeds.len(),
                    "newly_inserted": inserted,
                    "db_total": all.len(),
                }))
                .unwrap()
            );
        }
        Commands::AuditCitations { min_verified_date } => {
            let seeds = all_kanto_guides();
            let mut slugs = HashSet::new();
            let mut total_citations = 0usize;
            let mut unique_urls = HashSet::new();
            let mut issues = Vec::new();

            for g in &seeds {
                if !slugs.insert(g.slug.clone()) {
                    issues.push(format!("Duplicate guide slug: {}", g.slug));
                }
                match validate_citations_slice(&g.citations) {
                    Ok(valid) => {
                        total_citations += valid.len();
                        for c in valid {
                            unique_urls.insert(c.url);
                        }
                    }
                    Err(e) => {
                        issues.push(format!("Invalid citation in {}: {}", g.slug, e));
                    }
                }
                if g.japanese_terms.is_empty() {
                    issues.push(format!("Guide {} has no japanese_terms", g.slug));
                }
                if g.sections.worked_examples.is_empty() {
                    issues.push(format!("Guide {} has no worked_examples", g.slug));
                }
                if let Some(ref min_date) = min_verified_date {
                    if g.last_verified_at.as_str() < min_date.as_str() {
                        issues.push(format!(
                            "Guide {} last_verified_at ({}) is older than {}",
                            g.slug, g.last_verified_at, min_date
                        ));
                    }
                }
            }

            let mut calculator_sources_checked = 0usize;
            match japanhandbook::rules::try_load_calculator_rules() {
                Ok(rules) => {
                    if let Some(ref min_date) = min_verified_date {
                        if rules.verified_at.as_str() < min_date.as_str() {
                            issues.push(format!(
                                "calculator_rules.json verified_at ({}) is older than {}",
                                rules.verified_at, min_date
                            ));
                        }
                    }
                    for (tool, src) in rules.all_official_sources() {
                        calculator_sources_checked += 1;
                        if japanhandbook::citations::is_authoritative_url(&src.url) {
                            unique_urls.insert(src.url.clone());
                        } else {
                            issues.push(format!(
                                "Non-authoritative source URL in calculator_rules.json ({tool}): {}",
                                src.url
                            ));
                        }
                    }
                }
                Err(err) => issues.push(err),
            }

            let mut upstream_watches_checked = 0usize;
            let mut expected_tools: HashSet<String> = ["scam-check", "calendar"]
                .into_iter()
                .map(str::to_string)
                .collect();
            if let Some(tool_items) = japanhandbook::services::tools::list_tools()
                .get("tools")
                .and_then(|v| v.as_array())
            {
                for item in tool_items {
                    if let Some(slug) = item.get("slug").and_then(|s| s.as_str()) {
                        expected_tools.insert(slug.to_string());
                    }
                }
            }

            match japanhandbook::content::read_content_file("data_sources/upstream_watches.json") {
                Ok(raw) => match serde_json::from_str::<serde_json::Value>(&raw) {
                    Ok(doc) => {
                        if let Some(ref min_date) = min_verified_date {
                            match doc.get("verified_at").and_then(|v| v.as_str()) {
                                Some(ver) if ver >= min_date.as_str() => {}
                                Some(ver) => issues.push(format!(
                                    "upstream_watches.json verified_at ({ver}) is older than {min_date}"
                                )),
                                None => issues.push(
                                    "upstream_watches.json is missing verified_at".to_string(),
                                ),
                            }
                        }

                        let mut covered_tools = HashSet::new();
                        match doc.get("watches").and_then(|v| v.as_array()) {
                            Some(watches) if !watches.is_empty() => {
                                for watch in watches {
                                    upstream_watches_checked += 1;
                                    let wid = watch
                                        .get("id")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("<unnamed>");
                                    match watch.get("url").and_then(|v| v.as_str()) {
                                        Some(url)
                                            if japanhandbook::citations::is_authoritative_url(
                                                url,
                                            ) =>
                                        {
                                            unique_urls.insert(url.to_string());
                                        }
                                        Some(url) => issues.push(format!(
                                            "Non-authoritative watch URL in upstream_watches.json ({wid}): {url}"
                                        )),
                                        None => issues.push(format!(
                                            "Watch {wid} in upstream_watches.json is missing url"
                                        )),
                                    }
                                    if let Some(tools) =
                                        watch.get("tools").and_then(|v| v.as_array())
                                    {
                                        for t in tools {
                                            if let Some(slug) = t.as_str() {
                                                covered_tools.insert(slug.to_string());
                                            }
                                        }
                                    }
                                }
                            }
                            _ => issues.push(
                                "upstream_watches.json must contain a non-empty watches array"
                                    .to_string(),
                            ),
                        }

                        let mut missing_tools: Vec<String> = expected_tools
                            .difference(&covered_tools)
                            .cloned()
                            .collect();
                        missing_tools.sort();
                        for tool in missing_tools {
                            issues.push(format!(
                                "Tool '{tool}' has no upstream watch in data_sources/upstream_watches.json"
                            ));
                        }
                    }
                    Err(err) => {
                        issues.push(format!("Invalid data_sources/upstream_watches.json: {err}"))
                    }
                },
                Err(err) => {
                    issues.push(format!("Failed to read data_sources/upstream_watches.json: {err}"))
                }
            }

            let report = json!({
                "status": if issues.is_empty() { "pass" } else { "fail" },
                "guides_checked": seeds.len(),
                "total_citations": total_citations,
                "calculator_sources_checked": calculator_sources_checked,
                "upstream_watches_checked": upstream_watches_checked,
                "unique_primary_urls": unique_urls.len(),
                "issues": issues,
            });
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            if !issues.is_empty() {
                return Err(format!("Citation audit failed with {} issue(s)", issues.len()));
            }
        }
        Commands::ExportCorpus { out } => {
            let db = open_local_db(&cli.data_dir)?;
            let seeds = all_kanto_guides();
            let _ = db.seed_guides(&seeds).map_err(|e| e.to_string())?;

            let all = guides::list_all_guides(&db).map_err(|e| e.to_string())?;
            let md_dir = out.join("markdown");
            let json_dir = out.join("json");
            fs::create_dir_all(&md_dir).map_err(|e| e.to_string())?;
            fs::create_dir_all(&json_dir).map_err(|e| e.to_string())?;

            for g in &all {
                let slug = validate_path_segment(&g.slug, "guide slug")?;
                fs::write(
                    md_dir.join(format!("{slug}.md")),
                    guides::render_guide_markdown(g),
                )
                .map_err(|e| e.to_string())?;
                fs::write(
                    json_dir.join(format!("{slug}.json")),
                    serde_json::to_string_pretty(g).unwrap(),
                )
                .map_err(|e| e.to_string())?;
            }
            fs::write(
                out.join("llms.txt"),
                guides::render_llms_txt(&db).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            fs::write(
                out.join("llms-full.txt"),
                guides::render_llms_full_txt(&db).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            fs::write(
                out.join("openapi.json"),
                serde_json::to_string_pretty(&guides::render_openapi_spec()).unwrap(),
            )
            .map_err(|e| e.to_string())?;
            fs::write(
                out.join("taxonomy.json"),
                serde_json::to_string_pretty(
                    &guides::get_taxonomy_and_stats(&db).map_err(|e| e.to_string())?,
                )
                .unwrap(),
            )
            .map_err(|e| e.to_string())?;

            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "exported_guides": all.len(),
                    "output_dir": out.display().to_string(),
                }))
                .unwrap()
            );
        }
        Commands::Llms { full } => {
            let path = if full { "/llms-full.txt" } else { "/llms.txt" };
            let resp = http_request(&cli.url, "GET", path, &[], None)?;
            if resp.status != 200 {
                return Err(format!("HTTP {}: {}", resp.status, resp.text()));
            }
            print!("{}", resp.text());
        }
        Commands::Taxonomy => {
            let resp = http_request(&cli.url, "GET", "/api/v1/meta/taxonomy", &[], None)?;
            if resp.status != 200 {
                return Err(format!("HTTP {}: {}", resp.status, resp.text()));
            }
            let val = resp.json()?;
            println!("{}", serde_json::to_string_pretty(&val).unwrap());
        }
        Commands::Guides { action } => match action {
            GuidesCmd::List {
                region,
                prefecture,
                category,
                topic,
                q,
                format,
            } => {
                let mut params = Vec::new();
                if let Some(v) = region {
                    params.push(format!("region={}", url_encode_query(&v)));
                }
                if let Some(v) = prefecture {
                    params.push(format!("prefecture={}", url_encode_query(&v)));
                }
                if let Some(v) = category {
                    params.push(format!("category={}", url_encode_query(&v)));
                }
                if let Some(v) = topic {
                    params.push(format!("topic={}", url_encode_query(&v)));
                }
                if let Some(v) = q {
                    params.push(format!("q={}", url_encode_query(&v)));
                }
                if format == "md" {
                    params.push("format=md".to_string());
                }
                let path = if params.is_empty() {
                    "/api/v1/guides".to_string()
                } else {
                    format!("/api/v1/guides?{}", params.join("&"))
                };
                let resp = http_request(&cli.url, "GET", &path, &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                if format == "md" {
                    print!("{}", resp.text());
                } else {
                    println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
                }
            }
            GuidesCmd::Get { slug, format } => {
                let safe_slug = validate_path_segment(&slug, "guide slug")?;
                let path = if format == "md" {
                    format!("/api/v1/guides/{safe_slug}.md")
                } else {
                    format!("/api/v1/guides/{safe_slug}")
                };
                let resp = http_request(&cli.url, "GET", &path, &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                if format == "md" {
                    print!("{}", resp.text());
                } else {
                    println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
                }
            }
        },
        Commands::Requests { action } => match action {
            RequestsCmd::List { status, sort } => {
                let mut params = vec![format!("sort={}", url_encode_query(&sort))];
                if let Some(st) = status {
                    params.push(format!("status={}", url_encode_query(&st)));
                }
                let path = format!("/api/v1/requests?{}", params.join("&"));
                let resp = http_request(&cli.url, "GET", &path, &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            RequestsCmd::Create {
                title,
                question,
                region,
                prefecture,
                municipality,
                topic,
            } => {
                let key = cli
                    .api_key
                    .as_ref()
                    .map(ZeroizingSecret::as_str)
                    .ok_or_else(|| {
                        "Provide --api-key-stdin, JAPANHANDBOOK_API_KEY, or --api-key".to_string()
                    })?;
                let auth_val = format!("Bearer {key}");
                let body = json!({
                    "title": title,
                    "question": question,
                    "region": region,
                    "prefecture": prefecture,
                    "municipality": municipality,
                    "topic": topic,
                });
                let resp = http_json(
                    &cli.url,
                    "POST",
                    "/api/v1/requests",
                    &[("Authorization", &auth_val)],
                    Some(&body),
                )?;
                if resp.status != 201 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
        },
        Commands::Vault { action } => {
            let key = cli
                .api_key
                .as_ref()
                .map(ZeroizingSecret::as_str)
                .ok_or_else(|| {
                    "Provide --api-key-stdin, JAPANHANDBOOK_API_KEY, or --api-key for vault commands"
                        .to_string()
                })?;
            let auth_val = format!("Bearer {key}");
            match action {
                VaultCmd::PutItem {
                    kind,
                    json: raw_json,
                    passphrase,
                    passphrase_stdin,
                } => {
                    let passphrase = resolve_vault_passphrase(passphrase, passphrase_stdin)?;
                    let parsed: Value = serde_json::from_str(&raw_json)
                        .map_err(|e| format!("Invalid --json payload: {e}"))?;
                    let derived = derive_vault_key(passphrase.as_str(), None, None)?;
                    let env = encrypt_vault_json(&derived, &parsed, Some("jh-vault-v1"), 1)?;
                    let body = json!({ "item_kind": kind, "crypto_envelope": env });
                    let resp = http_json(
                        &cli.url,
                        "POST",
                        "/api/v1/vault/items",
                        &[("Authorization", &auth_val)],
                        Some(&body),
                    )?;
                    if resp.status != 201 {
                        return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                    }
                    println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
                }
                VaultCmd::GetItem {
                    id,
                    passphrase,
                    passphrase_stdin,
                } => {
                    let passphrase = resolve_vault_passphrase(passphrase, passphrase_stdin)?;
                    let safe_id = validate_path_segment(&id, "vault item id")?;
                    let resp = http_request(
                        &cli.url,
                        "GET",
                        &format!("/api/v1/vault/items/{safe_id}"),
                        &[("Authorization", &auth_val)],
                        None,
                    )?;
                    if resp.status != 200 {
                        return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                    }
                    let item = resp.json()?;
                    let decrypted =
                        decrypt_vault_json(passphrase.as_str(), item.get("item").unwrap_or(&item))?;
                    println!("{}", serde_json::to_string_pretty(&decrypted).unwrap());
                }
                VaultCmd::PutDoc {
                    kind,
                    file,
                    mime,
                    notes,
                    passphrase,
                    passphrase_stdin,
                } => {
                    let passphrase = resolve_vault_passphrase(passphrase, passphrase_stdin)?;
                    let mut bytes = fs::read(&file).map_err(|e| format!("Failed reading file: {e}"))?;
                    let filename = file
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("document.bin");
                    let derived = derive_vault_key(passphrase.as_str(), None, None)?;
                    let enc_res = encrypt_vault_document(&derived, filename, &mime, &notes, &bytes);
                    zeroize_bytes(&mut bytes);
                    let mut payload = enc_res?;
                    payload
                        .as_object_mut()
                        .unwrap()
                        .insert("doc_kind".to_string(), json!(kind));
                    let resp = http_json(
                        &cli.url,
                        "POST",
                        "/api/v1/vault/documents",
                        &[("Authorization", &auth_val)],
                        Some(&payload),
                    )?;
                    if resp.status != 201 {
                        return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                    }
                    println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
                }
                VaultCmd::GetDoc {
                    id,
                    out,
                    passphrase,
                    passphrase_stdin,
                } => {
                    let passphrase = resolve_vault_passphrase(passphrase, passphrase_stdin)?;
                    let safe_id = validate_path_segment(&id, "vault document id")?;
                    let meta_resp = http_request(
                        &cli.url,
                        "GET",
                        &format!("/api/v1/vault/documents/{safe_id}"),
                        &[("Authorization", &auth_val)],
                        None,
                    )?;
                    if meta_resp.status != 200 {
                        return Err(format!("HTTP {}: {}", meta_resp.status, meta_resp.text()));
                    }
                    let blob_resp = http_request(
                        &cli.url,
                        "GET",
                        &format!("/api/v1/vault/documents/{safe_id}/blob"),
                        &[("Authorization", &auth_val)],
                        None,
                    )?;
                    if blob_resp.status != 200 {
                        return Err(format!("HTTP {}: {}", blob_resp.status, blob_resp.text()));
                    }
                    let mut decrypted = decrypt_vault_document(
                        passphrase.as_str(),
                        &meta_resp.json()?,
                        &blob_resp.body,
                    )?;
                    let byte_count = decrypted.content.len();
                    let write_res = write_private_file(&out, &decrypted.content);
                    zeroize_bytes(&mut decrypted.content);
                    write_res?;
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "meta": decrypted.meta,
                            "bytes_written": byte_count,
                            "output_path": out.display().to_string(),
                        }))
                        .unwrap()
                    );
                }
            }
        }
        Commands::Match { profile_json } => {
            let profile: LocalHouseholdProfile = serde_json::from_str(&profile_json)
                .map_err(|e| format!("Invalid profile JSON: {e}"))?;
            let resp = http_request(&cli.url, "GET", "/api/v1/guides", &[], None)?;
            if resp.status != 200 {
                return Err(format!("HTTP {}: {}", resp.status, resp.text()));
            }
            let body = resp.json()?;
            let guides_list: Vec<Guide> = serde_json::from_value(
                body.get("guides").cloned().unwrap_or_else(|| json!([])),
            )
            .map_err(|e| format!("Failed parsing guides response: {e}"))?;

            let report = match_guides_locally(&profile, &guides_list);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        Commands::Search { query, limit } => {
            let path = format!(
                "/api/v1/search?q={}&limit={limit}",
                url_encode_query(&query)
            );
            let resp = http_request(&cli.url, "GET", &path, &[], None)?;
            if resp.status != 200 {
                return Err(format!("HTTP {}: {}", resp.status, resp.text()));
            }
            println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
        }
        Commands::ScamCheck { payload_json } => {
            let payload: Value = serde_json::from_str(&payload_json)
                .map_err(|e| format!("Invalid scam-check JSON: {e}"))?;
            let resp = http_json(
                &cli.url,
                "POST",
                "/api/v1/scam-check/analyze",
                &[],
                Some(&payload),
            )?;
            if resp.status != 200 {
                return Err(format!("HTTP {}: {}", resp.status, resp.text()));
            }
            println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
        }
        Commands::ScamTemplates => {
            let resp = http_request(&cli.url, "GET", "/api/v1/scam-check/templates", &[], None)?;
            if resp.status != 200 {
                return Err(format!("HTTP {}: {}", resp.status, resp.text()));
            }
            println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
        }
        Commands::Areas { action } => match action {
            AreasCmd::List { prefecture } => {
                let path = match prefecture {
                    Some(p) => format!("/api/v1/areas?pref={}", url_encode_query(&p)),
                    None => "/api/v1/areas".to_string(),
                };
                let resp = http_request(&cli.url, "GET", &path, &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            AreasCmd::Get { slug } => {
                let path = format!("/api/v1/areas/{}", url_encode_query(&slug));
                let resp = http_request(&cli.url, "GET", &path, &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            AreasCmd::Compare { slugs } => {
                let joined = slugs
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(",");
                let path = build_query_path(
                    "/api/v1/areas/compare",
                    &[("slugs", (!joined.is_empty()).then_some(joined.as_str()))],
                );
                get_and_print_json(&cli.url, &path)?;
            }
        },
        Commands::Packets { action } => match action {
            PacketsCmd::List => {
                let resp = http_request(&cli.url, "GET", "/api/v1/packets", &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            PacketsCmd::Get { slug } => {
                let path = format!("/api/v1/packets/{}", url_encode_query(&slug));
                let resp = http_request(&cli.url, "GET", &path, &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
        },
        Commands::Tools { action } => match action {
            ToolsCmd::List => {
                let resp = http_request(&cli.url, "GET", "/api/v1/tools", &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            ToolsCmd::PrPoints { payload_json } => {
                let payload: Value = serde_json::from_str(&payload_json)
                    .map_err(|e| format!("Invalid pr-points JSON: {e}"))?;
                let resp = http_json(
                    &cli.url,
                    "POST",
                    "/api/v1/tools/pr-points",
                    &[],
                    Some(&payload),
                )?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            ToolsCmd::TaxResidency { payload_json } => {
                let payload: Value = serde_json::from_str(&payload_json)
                    .map_err(|e| format!("Invalid tax-residency JSON: {e}"))?;
                let resp = http_json(
                    &cli.url,
                    "POST",
                    "/api/v1/tools/tax-residency",
                    &[],
                    Some(&payload),
                )?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            ToolsCmd::MoveoutCost { payload_json } => {
                let payload: Value = serde_json::from_str(&payload_json)
                    .map_err(|e| format!("Invalid moveout-cost JSON: {e}"))?;
                let resp = http_json(
                    &cli.url,
                    "POST",
                    "/api/v1/tools/moveout-cost",
                    &[],
                    Some(&payload),
                )?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            ToolsCmd::LoanFinder { payload_json } => {
                let payload: Value = serde_json::from_str(&payload_json)
                    .map_err(|e| format!("Invalid loan-finder JSON: {e}"))?;
                let resp = http_json(
                    &cli.url,
                    "POST",
                    "/api/v1/tools/loan-finder",
                    &[],
                    Some(&payload),
                )?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                println!("{}", serde_json::to_string_pretty(&resp.json()?).unwrap());
            }
            ToolsCmd::TakeHome { payload_json } => {
                post_json_and_print(
                    &cli.url,
                    "/api/v1/tools/take-home",
                    &payload_json,
                    "take-home",
                )?;
            }
            ToolsCmd::Furusato { payload_json } => {
                post_json_and_print(
                    &cli.url,
                    "/api/v1/tools/furusato",
                    &payload_json,
                    "furusato",
                )?;
            }
            ToolsCmd::MoveinCost { payload_json } => {
                post_json_and_print(
                    &cli.url,
                    "/api/v1/tools/movein-cost",
                    &payload_json,
                    "movein-cost",
                )?;
            }
            ToolsCmd::MailDecoder {
                q,
                category,
                urgency,
                doc,
            } => {
                let path = build_query_path(
                    "/api/v1/tools/mail-decoder",
                    &[
                        ("q", q.as_deref()),
                        ("category", category.as_deref()),
                        ("urgency", urgency.as_deref()),
                        ("doc", doc.as_deref()),
                    ],
                );
                get_and_print_json(&cli.url, &path)?;
            }
            ToolsCmd::MedicineChecker {
                q,
                category,
                verdict,
                med,
            } => {
                let path = build_query_path(
                    "/api/v1/tools/medicine-checker",
                    &[
                        ("q", q.as_deref()),
                        ("category", category.as_deref()),
                        ("verdict", verdict.as_deref()),
                        ("med", med.as_deref()),
                    ],
                );
                get_and_print_json(&cli.url, &path)?;
            }
            ToolsCmd::FormHelper {
                western_year,
                month,
                day,
                era,
                era_year,
                form,
            } => {
                let wy = western_year.map(|v| v.to_string());
                let mo = month.map(|v| v.to_string());
                let dy = day.map(|v| v.to_string());
                let ey = era_year.map(|v| v.to_string());
                let path = build_query_path(
                    "/api/v1/tools/form-helper",
                    &[
                        ("western_year", wy.as_deref()),
                        ("month", mo.as_deref()),
                        ("day", dy.as_deref()),
                        ("era", era.as_deref()),
                        ("era_year", ey.as_deref()),
                        ("form", form.as_deref()),
                    ],
                );
                get_and_print_json(&cli.url, &path)?;
            }
        },
        Commands::Phrases { q, category } => {
            let path = build_query_path(
                "/api/v1/phrases",
                &[("q", q.as_deref()), ("category", category.as_deref())],
            );
            get_and_print_json(&cli.url, &path)?;
        }
        Commands::Calendar {
            category,
            kind,
            q,
            ics,
            year,
            event_id,
            date,
        } => {
            let eid = event_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if date.is_some() && eid.is_none() {
                return Err("--date requires --event-id <ID>.".to_string());
            }
            if ics || eid.is_some() {
                let year_str = year.map(|y| y.to_string());
                let path = if let Some(id) = eid {
                    let base = format!("/calendar/event/{}.ics", url_encode_query(id));
                    build_query_path(
                        &base,
                        &[("date", date.as_deref()), ("year", year_str.as_deref())],
                    )
                } else {
                    build_query_path(
                        "/calendar.ics",
                        &[
                            ("filter", category.as_deref()),
                            ("year", year_str.as_deref()),
                        ],
                    )
                };
                let resp = http_request(&cli.url, "GET", &path, &[], None)?;
                if resp.status != 200 {
                    return Err(format!("HTTP {}: {}", resp.status, resp.text()));
                }
                print!("{}", resp.text());
            } else {
                if year.is_some() {
                    return Err("--year requires --ics or --event-id.".to_string());
                }
                let path = build_query_path(
                    "/api/v1/calendar",
                    &[
                        ("category", category.as_deref()),
                        ("kind", kind.as_deref()),
                        ("q", q.as_deref()),
                    ],
                );
                get_and_print_json(&cli.url, &path)?;
            }
        }
        Commands::Checklist { profile_json } => {
            post_json_and_print(
                &cli.url,
                "/api/v1/checklist",
                &profile_json,
                "checklist profile",
            )?;
        }
    }

    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}
