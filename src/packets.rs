use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use crate::citations::validate_citations_slice;
use crate::content::read_content_dir_json;
use crate::models::Citation;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PacketPhrase {
    pub situation: String,
    pub japanese: String,
    #[serde(default)]
    pub reading: String,
    #[serde(default)]
    pub romaji: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CounterPacket {
    pub slug: String,
    pub title: String,
    pub japanese_title: String,
    pub where_to_go: String,
    pub deadline: String,
    pub typical_fee: String,
    pub estimated_time: String,
    #[serde(default)]
    pub what_to_bring: Vec<String>,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub counter_phrases: Vec<PacketPhrase>,
    #[serde(default)]
    pub watch_out: Vec<String>,
    pub related_guide_slug: String,
    #[serde(default)]
    pub citations: Vec<Citation>,
    pub last_verified_at: String,
}

pub fn all_packets() -> &'static [CounterPacket] {
    static PACKETS: OnceLock<Vec<CounterPacket>> = OnceLock::new();
    PACKETS.get_or_init(|| {
        let entries = read_content_dir_json("packets")
            .unwrap_or_else(|e| panic!("Failed to load packets from CONTENT_DIR: {e}"));
        assert!(
            !entries.is_empty(),
            "No packet JSON files found under CONTENT_DIR/packets"
        );
        let mut seen_slugs = HashSet::with_capacity(entries.len());
        entries
            .into_iter()
            .map(|(path, raw)| {
                let expected_slug = Path::new(&path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_else(|| panic!("Invalid packet JSON filename: {path}"));
                let packet: CounterPacket = serde_json::from_str(&raw)
                    .unwrap_or_else(|e| panic!("Invalid packet JSON for {path}: {e}"));
                assert_eq!(
                    packet.slug, expected_slug,
                    "Packet JSON slug mismatch in {path}: expected {expected_slug}, got {}",
                    packet.slug
                );
                assert!(
                    seen_slugs.insert(packet.slug.clone()),
                    "Duplicate packet slug '{}' in {path}",
                    packet.slug
                );
                validate_citations_slice(&packet.citations)
                    .unwrap_or_else(|e| panic!("Invalid citations in packet {path}: {e}"));
                packet
            })
            .collect()
    })
}

pub fn find_packet(slug: &str) -> Option<&'static CounterPacket> {
    let needle = slug.trim().to_ascii_lowercase();
    all_packets().iter().find(|p| p.slug == needle)
}

pub fn find_packets_for_guide(guide_slug: &str) -> Vec<&'static CounterPacket> {
    let needle = guide_slug.trim();
    all_packets()
        .iter()
        .filter(|p| p.related_guide_slug == needle)
        .collect()
}

/// Compact, token-minimal Markdown representation of a City Hall Counter Packet for AI agents.
pub fn render_packet_markdown(packet: &CounterPacket) -> String {
    let mut lines = vec![
        "---".to_string(),
        format!("slug: {}", packet.slug),
        format!("title: {}", packet.title),
        format!("japanese_title: {}", packet.japanese_title),
        format!("related_guide: /api/v1/guides/{}.md", packet.related_guide_slug),
        format!("last_verified_at: {}", packet.last_verified_at),
        "---".to_string(),
        String::new(),
        format!("# {} ({})", packet.title, packet.japanese_title),
        String::new(),
        format!("- **Where to go**: {}", packet.where_to_go),
        format!("- **Deadline**: {}", packet.deadline),
        format!("- **Typical fee**: {}", packet.typical_fee),
        format!("- **Estimated time**: {}", packet.estimated_time),
        String::new(),
    ];
    if !packet.what_to_bring.is_empty() {
        lines.push("## What to Bring".to_string());
        for item in &packet.what_to_bring {
            lines.push(format!("- {item}"));
        }
        lines.push(String::new());
    }
    if !packet.steps.is_empty() {
        lines.push("## Counter Steps".to_string());
        for (i, step) in packet.steps.iter().enumerate() {
            lines.push(format!("{}. {step}", i + 1));
        }
        lines.push(String::new());
    }
    if !packet.counter_phrases.is_empty() {
        lines.push("## Japanese Counter Phrases".to_string());
        for ph in &packet.counter_phrases {
            lines.push(format!("- **{}**: 「{}」 (*{}*)", ph.situation, ph.japanese, ph.romaji));
        }
        lines.push(String::new());
    }
    if !packet.watch_out.is_empty() {
        lines.push("## Watch Out For".to_string());
        for w in &packet.watch_out {
            lines.push(format!("- {w}"));
        }
        lines.push(String::new());
    }
    lines.push("## Primary Sources".to_string());
    for c in &packet.citations {
        lines.push(format!("- [{}]({}) (`{}`, {})", c.title, c.url, c.authority_type, c.language));
    }
    lines.push(String::new());
    lines.join("\n")
}
