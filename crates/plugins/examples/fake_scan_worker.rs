//! A scripted stand-in for the plugin scan worker, for the scanner tests that need a worker to die at a set moment.
//!
//! It loads nothing. Every request gets a reply with one CLAP effect named after the bundle,
//! except that a bundle whose path contains "Crash" ends the process before its reply.
//! With `AUDIOBATCH_FAKE_WORKER_REQUESTS` set to a count, the process also ends when it reads a request beyond it,
//! as a worker does that a plugin of an earlier request brings down after its reply.

use std::io::{BufRead as _, Write as _};

use serde_json::{Value, json};

/// Environment variable with the number of requests that a process answers before it dies.
const REQUESTS_VARIABLE: &str = "AUDIOBATCH_FAKE_WORKER_REQUESTS";

/// Marks the reply line in the worker output, as the scan protocol does.
const REPLY_MARKER: &str = "AUDIOBATCH-SCAN-REPLY ";

/// Part of a bundle path that ends the process in place of a reply.
const CRASH_MARKER: &str = "Crash";

/// Answers the requests on stdin until it closes, and exits with status 1 where the script says so.
fn main() {
    let limit = std::env::var(REQUESTS_VARIABLE)
        .ok()
        .and_then(|count| count.parse::<usize>().ok());
    for (index, line) in std::io::stdin().lock().lines().enumerate() {
        let Ok(line) = line else {
            break;
        };
        let bundle = serde_json::from_str::<Value>(&line)
            .ok()
            .and_then(|request| request.get("bundle").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default();
        if limit.is_some_and(|limit| index >= limit) || bundle.contains(CRASH_MARKER) {
            std::process::exit(1);
        }
        let reply = json!({
            "plugins": [{
                "name": bundle,
                "class_id": "org.example.fake",
                "format": "CLAP",
                "bundle": bundle,
            }],
        });
        let mut stdout = std::io::stdout().lock();
        if writeln!(stdout, "{REPLY_MARKER}{reply}")
            .and_then(|()| stdout.flush())
            .is_err()
        {
            std::process::exit(1);
        }
    }
}
