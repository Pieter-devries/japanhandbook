use japanhandbook::boot_server;
use japanhandbook::config::Config;
use japanhandbook::logger::Logger;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_signal(_sig: std::ffi::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
fn install_signal_handlers() {
    extern "C" {
        fn signal(sig: std::ffi::c_int, handler: extern "C" fn(std::ffi::c_int)) -> usize;
    }
    const SIGINT: std::ffi::c_int = 2;
    const SIGTERM: std::ffi::c_int = 15;
    unsafe {
        signal(SIGINT, handle_signal);
        signal(SIGTERM, handle_signal);
    }
}

#[cfg(not(unix))]
fn install_signal_handlers() {}

fn main() {
    install_signal_handlers();

    let config = Config::from_env();
    let logger = Logger::new(&config.log_level);

    let mut running = match boot_server(config, logger) {
        Ok(srv) => srv,
        Err(err) => {
            eprintln!("Failed to start japanhandbook-server: {err}");
            std::process::exit(1);
        }
    };

    let mut accept_failed = false;
    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        if running.is_accept_finished() {
            eprintln!("Fatal: HTTP accept loop terminated unexpectedly");
            accept_failed = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }

    running.shutdown();
    if accept_failed {
        std::process::exit(1);
    }
}
