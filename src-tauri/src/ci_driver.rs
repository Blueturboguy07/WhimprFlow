//! ONLY on the test branch: runs JavaScript in a window and tells which windows are visible (a Mac web view has no remote debugging).
use std::io::{BufRead, BufReader, Write};
use tauri::{AppHandle, Manager};
pub fn start(app: &AppHandle) {
    let Some(port) = std::env::var("CI_DRIVER_PORT").ok().and_then(|p| p.parse::<u16>().ok()) else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).expect("ci driver port");
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            let ask: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
            let answer = match (ask["label"].as_str(), ask["js"].as_str()) {
                (Some(label), Some(js)) => match app.get_webview_window(label) {
                    Some(w) => {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let _ = w.eval_with_callback(js, move |r| { let _ = tx.send(r); });
                        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap_or("\"<no answer>\"".into())
                    }
                    None => "\"<no window>\"".into(),
                },
                _ => {
                    let all: serde_json::Map<_, _> = app.webview_windows().iter().map(|(l, w)| (l.clone(), serde_json::json!(w.is_visible().unwrap_or(false)))).collect();
                    serde_json::Value::Object(all).to_string()
                }
            };
            let _ = writeln!(&stream, "{}", answer.replace('\n', " "));
        }
    });
}
