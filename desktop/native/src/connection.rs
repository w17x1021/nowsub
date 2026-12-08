use serde_json::{json, Map, Value};
use std::{
    io,
    net::TcpStream,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
        Arc,
    },
    thread,
    time::Duration,
};
use tungstenite::{stream::MaybeTlsStream, Message};
use url::Url;
use nowsub_state::log;

pub fn start(
    endpoint: Url,
    language: String,
    commands: Receiver<Value>,
    shutdown: Arc<AtomicBool>,
    notify: impl Fn(Value) + Send + 'static,
) {
    thread::spawn(move || {
        let mut desired = [json!({"type":"set_language","lang":language}), Value::Null];
        let mut selected_input = None;
        let mut audcore_input = None;
        let mut style = Map::new();
        let mut list_inputs = false;
        let mut connection_failed = false;
        let mut saw_inputs = false;
        const RETRY: Duration = Duration::from_millis(350);
        while !shutdown.load(Ordering::Relaxed) {
            if let Ok((mut socket, _)) = tungstenite::connect(endpoint.as_str()) {
                connection_failed = false;
                log::info("connection", "caption_api_connected");
                let stream: &TcpStream = match socket.get_ref() {
                    MaybeTlsStream::Plain(raw) => raw,
                    MaybeTlsStream::Rustls(tls) => &tls.sock,
                    _ => break,
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(65)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let initial = desired
                    .iter()
                    .filter(|value| !value.is_null())
                    .cloned()
                    .chain(list_inputs.then(|| json!({"type":"get_inputs"})))
                    .chain(selected_input.iter().cloned())
                    .chain(audcore_input.iter().cloned())
                    .chain((!style.is_empty()).then(|| json!({"type":"set_style","data":style})));
                if initial
                    .into_iter()
                    .all(|item| socket.send(Message::Text(item.to_string())).is_ok())
                {
                    let mut saw_audcore = false;
                    let mut last_beat = std::time::Instant::now();
                    'connected: while !shutdown.load(Ordering::Relaxed) {
                        // heartbeat 保活：服务端约 15s 空闲会断开
                        if last_beat.elapsed() >= Duration::from_secs(5) {
                            last_beat = std::time::Instant::now();
                            if socket.send(Message::Text("{\"type\":\"ping\"}".to_owned())).is_err() {
                                break 'connected;
                            }
                        }
                        for item in commands.try_iter().take(64) {
                            remember(
                                &item,
                                &mut desired,
                                &mut selected_input,
                                &mut audcore_input,
                                &mut style,
                                &mut list_inputs,
                            );
                            if socket.send(Message::Text(item.to_string())).is_err() {
                                break 'connected;
                            }
                        }
                        match socket.read() {
                            Ok(Message::Text(text)) if text.len() <= 65536 => {
                                if let Ok(value) = serde_json::from_str(&text) {
                                    let value: Value = value;
                                    if value["type"] == "inputs" {
                                        if value["devices"].is_array() && !value["devices"].as_array().unwrap().is_empty() {
                                            saw_inputs = true;
                                        }
                                        if value["locked"] == true {
                                            saw_audcore = true;
                                        } else if saw_audcore && value["locked"] == false {
                                            audcore_input = None;
                                            saw_audcore = false;
                                        }
                                    }
                                    notify(value);
                                }
                            }
                            Ok(Message::Close(_)) => break,
                            Ok(_) => {}
                            Err(tungstenite::Error::Io(e))
                                if matches!(
                                    e.kind(),
                                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                                ) => {}
                            Err(error) => {
                                log::warn("connection", format_args!("caption_api_error {error}"));
                                break;
                            }
                        }
                    }
                }
                let _ = socket.close(None);
                if !shutdown.load(Ordering::Relaxed) {
                    log::warn("connection", "caption_api_disconnected");
                    if list_inputs && !saw_inputs {
                        notify(json!({"type":"inputs","offline":true}));
                    }
                }
            } else if !connection_failed {
                log::warn("connection", "caption_api_waiting");
                connection_failed = true;
            }
            if let Ok(command) = commands.recv_timeout(RETRY) {
                remember(
                    &command,
                    &mut desired,
                    &mut selected_input,
                    &mut audcore_input,
                    &mut style,
                    &mut list_inputs,
                );
            }
            for item in commands.try_iter().take(64) {
                remember(
                    &item,
                    &mut desired,
                    &mut selected_input,
                    &mut audcore_input,
                    &mut style,
                    &mut list_inputs,
                );
            }
        }
    });
}

fn remember(
    item: &Value,
    desired: &mut [Value; 2],
    input: &mut Option<Value>,
    audcore: &mut Option<Value>,
    style: &mut Map<String, Value>,
    list: &mut bool,
) {
    match item["type"].as_str() {
        Some("set_language") => desired[0] = item.clone(),
        Some("set_translation") => desired[1] = item.clone(),
        Some("set_input" | "lock_audcore_input") => {
            if item["id"].as_str().and_then(|id| id.strip_prefix("aud-io:")).is_some_and(nowsub_core::audcore_source) {
                *audcore = Some(item.clone());
            } else if item["type"] == "set_input" && audcore.is_none() {
                *input = Some(item.clone());
            }
        }
        Some("get_inputs") => *list = true,
        Some("set_style") => {
            if let Some(data) = item["data"].as_object() {
                style.extend(data.clone());
            }
        }
        _ => {}
    }
}
