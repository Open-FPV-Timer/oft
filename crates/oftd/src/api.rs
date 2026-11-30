//! HTTP + WebSocket handlers for the OFT Protocol (spec §6.3, §6.4).

use crate::protocol::{Config, Sub, API_PREFIX};
use crate::timer::{Outgoing, Timer};
use axum::extract::ws::{Message as WsMsg, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::body::Bytes;
use serde_json::json;
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub fn router(timer: Arc<Timer>) -> Router {
    let api = Router::new()
        .route("/info", get(info))
        .route("/config", get(get_config).put(put_config))
        .route("/config/save", get(get_config_save).post(post_config_save).delete(delete_config_save))
        // A C5's firmware can outgrow the default 2 MB body limit.
        .route("/fw/node", get(get_fw_node).post(post_fw_node).layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024)))
        .route("/status", get(status))
        .route("/time", get(time))
        .route("/crossings", get(crossings))
        .route("/samples", get(samples))
        .route("/stream", get(stream))
        .route_layer(axum::middleware::from_fn_with_state(timer.clone(), write_guard))
        // After the guard: choosing the writer needs no key, but is for the Timer's own page.
        .route("/control", get(get_control).post(post_control));
    Router::new().nest(API_PREFIX, api).route("/", get(root)).with_state(timer)
}

/// The built-in diagnostics page (the same file every Timer host serves).
async fn root() -> axum::response::Html<&'static str> {
    axum::response::Html(include_str!("../../../web/timer.html"))
}

/// While a claim holds control, a write must carry its key (spec §6.6).
async fn write_guard(State(t): State<Arc<Timer>>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if req.method() != axum::http::Method::GET {
        let key = req.headers().get("OFT-Control").and_then(|v| v.to_str().ok());
        let mut control = t.control.lock().unwrap();
        if control.expire(t.now_us()) {
            let _ = t.events.send(Outgoing::Control);
        }
        if !control.allows(key) {
            let who = control.holder().map(|h| h.name.as_str().to_string()).unwrap_or_default();
            return (StatusCode::LOCKED, Json(json!({"error": format!("controlled by {who}")}))).into_response();
        }
    }
    next.run(req).await
}

async fn get_control(State(t): State<Arc<Timer>>) -> Json<serde_json::Value> {
    Json(t.control_json())
}

/// `{"grant": <claim id>}` or `{"grant": null}`. The field must be there: an empty body
/// must not free control by accident.
#[derive(Deserialize)]
struct Grant {
    #[serde(default, deserialize_with = "present")]
    grant: Option<Option<u32>>,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<u32>>, D::Error> {
    Option::<u32>::deserialize(d).map(Some)
}

/// Whether a request comes from a page this Timer served: a browser sends `Origin` with
/// every POST, and for the Timer's own page it names the host the request went to. Pages
/// from elsewhere cannot fake it, and other clients do not send it.
fn from_own_page(h: &axum::http::HeaderMap) -> bool {
    let get = |name| h.get(name).and_then(|v: &axum::http::HeaderValue| v.to_str().ok());
    match (get("origin"), get("host")) {
        (Some(origin), Some(host)) => oft_core::control::same_origin(origin, host),
        _ => false,
    }
}

/// Hand control to a standing claim, or to nobody. Needs no key: it is the way back in
/// when the holder is the wrong one. Only for the Timer's own page, so that no other
/// client can take control for itself.
async fn post_control(State(t): State<Arc<Timer>>, headers: axum::http::HeaderMap, Json(g): Json<Grant>) -> Response {
    if !from_own_page(&headers) {
        return (StatusCode::FORBIDDEN, Json(json!({"error": oft_core::control::OWN_PAGE_ONLY}))).into_response();
    }
    let Some(grant) = g.grant else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "expected grant: a claim id or null"}))).into_response();
    };
    if t.control.lock().unwrap().grant(grant).is_err() {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "no such claim"}))).into_response();
    }
    let _ = t.events.send(Outgoing::Control);
    Json(t.control_json()).into_response()
}

/// Where control stands, for one stream: the holder, the stream's own claim, and the key
/// if that claim is the holder.
fn control_msg(t: &Timer, mine: Option<(u32, u32)>) -> String {
    let c = t.control.lock().unwrap();
    // Another stream may have taken the claim up since (it came back with the key).
    let mine = mine.filter(|(id, owner)| c.get(*id).is_some_and(|x| x.owner == *owner)).map(|(id, _)| id);
    let mut v = json!({ "type": "control", "holder": c.holder().map(|h| json!({ "id": h.id, "name": h.name.as_str() })), "claim": mine });
    if let Some(h) = c.holder().filter(|h| Some(h.id) == mine) {
        v["key"] = String::from_utf8_lossy(&h.key_text()).into_owned().into();
    }
    v.to_string()
}

async fn info(State(t): State<Arc<Timer>>) -> Json<serde_json::Value> {
    Json(t.info())
}

async fn get_config(State(t): State<Arc<Timer>>) -> Json<Config> {
    Json(t.inner.lock().unwrap().config.clone())
}

async fn put_config(State(t): State<Arc<Timer>>, Json(c): Json<Config>) -> Response {
    if let Err(e) = c.check() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response();
    }
    t.set_config(c.clone());
    Json(c).into_response()
}

/// `{"saved", "current_is_saved"}` (spec §6.3), or 404 on a Timer started without a
/// settings file.
fn save_state(t: &Timer) -> Response {
    if t.cfg.settings.is_none() {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "this Timer does not keep settings (oftd was started without a settings file)"}))).into_response();
    }
    let inner = t.inner.lock().unwrap();
    Json(json!({ "saved": inner.saved.is_some(), "current_is_saved": inner.saved.as_ref() == Some(&inner.config) })).into_response()
}

async fn get_config_save(State(t): State<Arc<Timer>>) -> Response {
    save_state(&t)
}

/// Store the config in use as the power-on config.
async fn post_config_save(State(t): State<Arc<Timer>>) -> Response {
    if t.cfg.settings.is_none() {
        return save_state(&t);
    }
    let config = t.inner.lock().unwrap().config.clone();
    match t.save_config(Some(config)) {
        Ok(()) => save_state(&t),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response(),
    }
}

/// Forget the power-on config: the built-in defaults at the next start.
async fn delete_config_save(State(t): State<Arc<Timer>>) -> Response {
    if t.cfg.settings.is_none() {
        return save_state(&t);
    }
    match t.save_config(None) {
        Ok(()) => save_state(&t),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response(),
    }
}

/// The Node update in progress or the last one's result; 404 on a Timer that cannot
/// update its Node.
async fn get_fw_node(State(t): State<Arc<Timer>>) -> Response {
    if t.cfg.node_fw.is_none() {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "this Timer cannot update its Node"}))).into_response();
    }
    Json(t.node_fw.lock().unwrap().clone()).into_response()
}

#[derive(Deserialize)]
struct FwNodeQ {
    /// Where in an ESP32 Node's flash the file goes; the firmware's place if absent.
    offset: Option<u32>,
}

/// Start a Node update; the body is the firmware file.
async fn post_fw_node(State(t): State<Arc<Timer>>, Query(q): Query<FwNodeQ>, body: Bytes) -> Response {
    if t.cfg.node_fw.is_none() {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "this Timer cannot update its Node"}))).into_response();
    }
    match crate::nodefw::start(t, body.to_vec(), q.offset) {
        Ok(state) => Json(state).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

async fn status(State(t): State<Arc<Timer>>) -> Json<crate::protocol::StatusJson> {
    Json(t.status())
}

async fn time(State(t): State<Arc<Timer>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "time_us": t.now_us(), "boot_id": t.boot_id }))
}

#[derive(Deserialize)]
struct SinceQ {
    #[serde(default)]
    since: u64,
}

async fn crossings(State(t): State<Arc<Timer>>, Query(q): Query<SinceQ>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "boot_id": t.boot_id, "crossings": t.crossings_since(q.since) }))
}

#[derive(Deserialize)]
struct SamplesQ {
    seat: u8,
    from: u64,
    to: u64,
}

async fn samples(State(t): State<Arc<Timer>>, Query(q): Query<SamplesQ>) -> Response {
    match t.samples(q.seat, q.from, q.to) {
        Some(s) => Json(s).into_response(),
        None => (StatusCode::NOT_FOUND, Json(serde_json::json!({"error": "no samples for that seat and window"}))).into_response(),
    }
}

async fn stream(ws: WebSocketUpgrade, State(t): State<Arc<Timer>>) -> Response {
    ws.on_upgrade(move |socket| handle_ws(socket, t))
}

async fn handle_ws(socket: WebSocket, t: Arc<Timer>) {
    t.clients.fetch_add(1, Ordering::Relaxed);
    let (mut tx, mut rx) = socket.split();
    let mut events = t.events.subscribe();
    let mut sub = Sub::default();
    let mut decim_count: [u32; 8] = [0; 8];
    // This stream's control claim; it ends with the stream.
    let mut claim: Option<(u32, u32)> = None;
    // The last crossing sent on this stream. Crossings go out in `seq` order with none left
    // out (spec §6.4): after falling behind, the ones missed are sent from the Timer's list.
    let mut sent_seq: u64 = 0;

    let hello = t.hello_json();
    if tx.send(WsMsg::Text(hello.to_string().into())).await.is_err() {
        t.clients.fetch_sub(1, Ordering::Relaxed);
        return;
    }
    let _ = tx.send(WsMsg::Text(control_msg(&t, claim).into())).await;

    loop {
        tokio::select! {
            incoming = rx.next() => {
                match incoming {
                    Some(Ok(WsMsg::Text(txt))) => {
                        match serde_json::from_str::<serde_json::Value>(&txt) {
                            Ok(v) if v.get("type").and_then(|x| x.as_str()) == Some("sub") => {
                                match serde_json::from_value::<Sub>(v) {
                                    Ok(s) => {
                                        // Replay missed crossings on request.
                                        if let Some(cs) = s.crossings.as_ref() {
                                            // From `since` if given, otherwise from now on.
                                            sent_seq = cs.since.unwrap_or_else(|| t.crossings_since(0).last().map_or(0, |c| c.seq));
                                            for c in t.crossings_since(sent_seq) {
                                                sent_seq = c.seq;
                                                let _ = tx.send(WsMsg::Text(serde_json::to_string(&c).unwrap().into())).await;
                                            }
                                        }
                                        sub = s;
                                        let _ = tx.send(WsMsg::Text(serde_json::json!({"type":"ack","for":"sub"}).to_string().into())).await;
                                    }
                                    Err(e) => {
                                        let _ = tx.send(WsMsg::Text(serde_json::json!({"type":"error","code":"bad_sub","msg":e.to_string()}).to_string().into())).await;
                                    }
                                }
                            }
                            Ok(v) if v.get("type").and_then(|x| x.as_str()) == Some("control") => {
                                // Every stream, this one included, hears the outcome as an event.
                                if v.get("release").and_then(|x| x.as_bool()) == Some(true) {
                                    if let Some(mine) = claim.take() {
                                        t.control.lock().unwrap().leave(mine, false, t.now_us());
                                    }
                                    let _ = t.events.send(Outgoing::Control);
                                } else if let Some(name) = v.get("claim").and_then(|x| x.as_str()) {
                                    let key = v.get("key").and_then(|x| x.as_str());
                                    let made = t.control.lock().unwrap().claim(claim, name, key, t.now_us() as u32);
                                    match made {
                                        Ok(mine) => {
                                            claim = Some(mine);
                                            let _ = t.events.send(Outgoing::Control);
                                        }
                                        Err(_) => {
                                            let _ = tx.send(WsMsg::Text(json!({"type":"error","code":"control_full","msg":"this Timer has no room for another claim"}).to_string().into())).await;
                                        }
                                    }
                                } else {
                                    let _ = tx.send(WsMsg::Text(json!({"type":"error","code":"bad_control","msg":"expected \"claim\" or \"release\""}).to_string().into())).await;
                                }
                            }
                            Ok(v) if v.get("type").and_then(|x| x.as_str()) == Some("ping") => {
                                let _ = tx.send(WsMsg::Text(serde_json::json!({"type":"pong","time_us":t.now_us()}).to_string().into())).await;
                            }
                            Ok(_) => {
                                let _ = tx.send(WsMsg::Text(serde_json::json!({"type":"error","code":"unknown_type"}).to_string().into())).await;
                            }
                            Err(e) => {
                                let _ = tx.send(WsMsg::Text(serde_json::json!({"type":"error","code":"bad_json","msg":e.to_string()}).to_string().into())).await;
                            }
                        }
                    }
                    Some(Ok(WsMsg::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
            ev = events.recv() => {
                let ev = match ev {
                    Ok(ev) => ev,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        // Events were missed. Samples are gone; crossings are sent from the list.
                        if sub.crossings.is_some() {
                            for c in t.crossings_since(sent_seq) {
                                sent_seq = c.seq;
                                if tx.send(WsMsg::Text(serde_json::to_string(&c).unwrap().into())).await.is_err() { break; }
                            }
                        }
                        continue;
                    }
                    Err(_) => break,
                };
                let text = match &ev {
                    Outgoing::Crossing(c) if sub.crossings.is_some() && c.seq > sent_seq => {
                        // Any that came before it and were not sent go first.
                        let mut text = None;
                        for m in t.crossings_since(sent_seq) {
                            if m.seq >= c.seq { break; }
                            sent_seq = m.seq;
                            if tx.send(WsMsg::Text(serde_json::to_string(&m).unwrap().into())).await.is_err() { break; }
                        }
                        if c.seq > sent_seq { sent_seq = c.seq; text = Some(serde_json::to_string(c).unwrap()); }
                        text
                    }
                    Outgoing::Samples(s) => match &sub.samples {
                        Some(sel) if sel.seats.includes(s.seat) => {
                            let d = sel.decimate.max(1);
                            if d == 1 {
                                Some(serde_json::to_string(s).unwrap())
                            } else {
                                // Keep every d-th sample, stitched across batches.
                                let idx = s.seat as usize % 8;
                                let mut out = Vec::new();
                                let mut first_t0 = None;
                                for (k, &p) in s.p.iter().enumerate() {
                                    if decim_count[idx] == 0 {
                                        if first_t0.is_none() { first_t0 = Some(s.t0 + k as u64 * s.dt_us as u64); }
                                        out.push(p);
                                    }
                                    decim_count[idx] = (decim_count[idx] + 1) % d;
                                }
                                first_t0.map(|t0| serde_json::to_string(&crate::protocol::SamplesJson { kind: "samples", seat: s.seat, t0, dt_us: s.dt_us * d, p: out, nf: s.nf }).unwrap())
                            }
                        }
                        _ => None,
                    },
                    Outgoing::Status(st) if sub.status => Some(serde_json::to_string(st).unwrap()),
                    Outgoing::Control => Some(control_msg(&t, claim)),
                    _ => None,
                };
                if let Some(text) = text {
                    if tx.send(WsMsg::Text(text.into())).await.is_err() { break; }
                }
            }
        }
    }
    // A holder keeps control for a while after its stream drops, to come back to.
    if let Some(mine) = claim {
        t.control.lock().unwrap().leave(mine, true, t.now_us());
        let _ = t.events.send(Outgoing::Control);
    }
    t.clients.fetch_sub(1, Ordering::Relaxed);
}
