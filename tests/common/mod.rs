#![allow(dead_code)]

use japanhandbook::boot_server;
use japanhandbook::config::Config;
use japanhandbook::crypto::uuid_v4;
use japanhandbook::http_client::{http_json, http_request, ClientResponse};
use japanhandbook::http_server::RunningServer;
use japanhandbook::logger::Logger;
use japanhandbook::services::auth;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub struct TestServer {
    pub server: RunningServer,
    pub base_url: String,
    pub ops_base_url: Option<String>,
    pub data_dir: PathBuf,
    pub logs: Arc<Mutex<Vec<String>>>,
}

impl TestServer {
    pub fn start() -> Self {
        Self::start_with(|_| {})
    }

    pub fn start_with<F: FnOnce(&mut Config)>(customize: F) -> Self {
        let data_dir = std::env::temp_dir().join(format!("jh-test-{}", uuid_v4()));
        fs::create_dir_all(&data_dir).expect("create temp test dir");

        let mut config = Config {
            host: "127.0.0.1".to_string(),
            port: 0,
            data_dir: data_dir.clone(),
            rate_limit_max: 500,
            auth_rate_limit_max: 200,
            not_found_rate_limit_max: 200,
            worker_threads: 4,
            ..Default::default()
        };
        customize(&mut config);

        let (logger, logs) = Logger::with_capture("debug");
        let server = boot_server(config, logger).expect("boot test server");
        let base_url = server.base_url.clone();
        let ops_base_url = server.ops_base_url.clone();

        Self {
            server,
            base_url,
            ops_base_url,
            data_dir,
            logs,
        }
    }

    pub fn get(&self, path: &str) -> ClientResponse {
        http_request(&self.base_url, "GET", path, &[], None).expect("GET request")
    }

    pub fn get_with_headers(&self, path: &str, headers: &[(&str, &str)]) -> ClientResponse {
        http_request(&self.base_url, "GET", path, headers, None).expect("GET request")
    }

    pub fn json(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&Value>,
    ) -> ClientResponse {
        http_json(&self.base_url, method, path, headers, body).expect("JSON request")
    }

    pub fn register_user(&self, email: &str, display_name: &str) -> (Value, String) {
        let resp = self.json(
            "POST",
            "/api/v1/auth/register",
            &[],
            Some(&json!({
                "email": email,
                "password": "CorrectHorseBatteryStaple!2026",
                "display_name": display_name,
            })),
        );
        assert_eq!(resp.status, 201, "register failed: {}", resp.text());
        let body = resp.json().expect("register json");
        let token = body["session_token"].as_str().unwrap().to_string();
        (body["user"].clone(), token)
    }

    pub fn create_maintainer(&self, email: &str, display_name: &str) -> (Value, String) {
        let password = "MaintainerStrongPassword!2026";
        auth::bootstrap_maintainer(&self.server.state.db, email, password, Some(display_name))
            .expect("bootstrap maintainer");
        let resp = self.json(
            "POST",
            "/api/v1/auth/login",
            &[],
            Some(&json!({
                "email": email,
                "password": password,
            })),
        );
        assert_eq!(resp.status, 200, "maintainer login failed: {}", resp.text());
        let body = resp.json().expect("login json");
        let token = body["session_token"].as_str().unwrap().to_string();
        (body["user"].clone(), token)
    }

    pub fn create_api_key(&self, session_token: &str, name: &str, scopes: Option<&[&str]>) -> (Value, String) {
        let auth_hdr = format!("Bearer {session_token}");
        let mut payload = json!({ "name": name });
        if let Some(sc) = scopes {
            payload["scopes"] = json!(sc);
        }
        let resp = self.json(
            "POST",
            "/api/v1/api-keys",
            &[("Authorization", &auth_hdr)],
            Some(&payload),
        );
        assert_eq!(resp.status, 201, "create api key failed: {}", resp.text());
        let body = resp.json().expect("api key json");
        let secret = body["secret_key"].as_str().unwrap().to_string();
        (body["api_key"].clone(), secret)
    }

    pub fn captured_logs_string(&self) -> String {
        self.logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .join("\n")
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.server.shutdown();
        let _ = fs::remove_dir_all(&self.data_dir);
    }
}
