//! HttpService's real requests. Each request runs on its own thread (ureq);
//! the calling script yields on the task scheduler until the answer is in
//! (services.luau polls `poll` once a frame), as Studio's *Async calls yield.
//! Studio's rules, checked in a Run test (Studio 0.744, an offline Studio):
//! - HttpEnabled off: "HTTP requests are not enabled. Enable via Experience
//!   Settings", with "Go to Experience Settings and turn on Allow HTTP
//!   requests." printed once first (blue).
//! - Classic's own domains: "HttpService is not allowed to access that Classic
//!   resource"; not http(s): "URL must be http"; a GET / HEAD with a Body:
//!   "Invalid request options, Body should be empty for 'GET' or 'HEAD'
//!   method"; RequestAsync without Url: "Invalid request options".
//! - Get/PostAsync on a non-2xx answer: "HTTP 404 (Not Found)" over
//!   HTTP/1.1, "HTTP 404" over HTTP/2; transport failures "HttpError:
//!   ConnectFail" / "DnsResolve"; lower-case or unknown methods "HttpError:
//!   Aborted". Restricted headers, header and URL types, Body checks and
//!   the scheme are checked before HttpEnabled. (Measured in the real,
//!   signed-in Studio 0.746 against httpbin.org.)

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

pub struct Response {
    pub status: u16,
    pub status_message: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

type Done = HashMap<u64, Result<Response, String>>;

fn done() -> &'static Mutex<Done> {
    static D: OnceLock<Mutex<Done>> = OnceLock::new();
    D.get_or_init(|| Mutex::new(HashMap::new()))
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// Classic's own web services are off limits to HttpService.
pub fn is_classic_domain(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host);
    let host = host.split(':').next().unwrap_or("").to_ascii_lowercase();
    // (rbxcdn.com is reachable: Studio fetched tr.rbxcdn.com, 404.)
    host == "online.invalid" || host.ends_with(".online.invalid")
}

/// Headers scripts may not set (Studio 0.746: 'Header "Host" is not
/// allowed!'); Cookie, Origin, Authorization… are allowed.
pub fn restricted_header(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("classic-")
        || matches!(n.as_str(), "user-agent" | "content-length" | "host" | "connection" | "accept-encoding" | "x-forwarded-for")
}

/// The script's headers plus what Studio adds to every request (seen at
/// httpbin.org/headers): Accept */*, Cache-Control no-cache, Classic-Id (the
/// place id), a W3C Traceparent and Studio's User-Agent. (Studio also asks
/// for deflate / zstd; here only gzip, which the client decodes.)
pub fn studio_headers(mut h: Vec<(String, String)>, place_id: i64) -> Vec<(String, String)> {
    let has = |h: &[(String, String)], k: &str| h.iter().any(|(n, _)| n.eq_ignore_ascii_case(k));
    if !has(&h, "Accept") {
        h.push(("Accept".into(), "*/*".into()));
    }
    if !has(&h, "Cache-Control") {
        h.push(("Cache-Control".into(), "no-cache".into()));
    }
    h.push(("Classic-Id".into(), place_id.to_string()));
    let r = |n: usize| -> String {
        let mut x = renge_core::time::SystemTime::now().duration_since(renge_core::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0) as u64
            ^ NEXT.load(Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                format!("{:x}", (x >> (i % 8)) & 0xf)
            })
            .collect()
    };
    h.push(("Traceparent".into(), format!("00-{}-{}-00", r(32), r(16))));
    h
}

pub fn start(req: Request) -> u64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    {
    std::thread::Builder::new()
        .name("renge-http".into())
        .spawn(move || {
            let r = {
                let _p = renge_core::profiler::scope("http_request", renge_core::profiler::Cat::Network);
                run(req)
            };
            done().lock().unwrap().insert(id, r);
        })
        .ok();
    id
    }
}

/// Synthetic 200 OK JSON answers for internal Studio/CoreScript requests
/// targeting local multi-client test players (`UserId <= 0`: `Player1 = -1`,
/// `Player2 = -2`, …). Live Classic web APIs reject negative UserIds with HTTP
/// 400 (causing unhandled Promise rejections in CoreScripts like
/// `SocialContextToastDispatcher`) or return empty profiles that CoreScripts
/// retry in a tight loop until HTTP 429 rate-limited.
fn local_test_user_response(req: &Request) -> Option<Response> {
    let json_ok = |body: String| Response {
        status: 200,
        status_message: "OK".to_string(),
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body: body.into_bytes(),
    };
    let rest = req.url.split_once("://").map(|(_, r)| r)?;
    let (host_port, path_and_query) = rest.split_once('/')?;
    let host = host_port.split(':').next()?.to_ascii_lowercase();
    let (path, query) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));

    // GET https://friends.online.invalid/v1/users/{uid}/friends/statuses?userIds=...
    if host == "friends.online.invalid"
        && req.method.eq_ignore_ascii_case("GET")
        && path.starts_with("v1/users/")
        && path.ends_with("/friends/statuses")
    {
        let uid_str = path
            .strip_prefix("v1/users/")?
            .strip_suffix("/friends/statuses")?;
        let uid: i64 = uid_str.parse().ok()?;
        let mut target_ids: Vec<i64> = Vec::new();
        for pair in query.split('&') {
            if let Some(vals) = pair.strip_prefix("userIds=") {
                for s in vals.split([',']) {
                    if let Ok(id) = s.trim().parse::<i64>() {
                        target_ids.push(id);
                    }
                }
            }
        }
        if uid <= 0 || (!target_ids.is_empty() && target_ids.iter().all(|&id| id <= 0)) {
            let data: Vec<serde_json::Value> = target_ids
                .into_iter()
                .map(|id| serde_json::json!({ "id": id, "status": "NotFriends" }))
                .collect();
            return Some(json_ok(serde_json::json!({ "data": data }).to_string()));
        }
    }

    // GET https://groups.online.invalid/v2/users/{uid}/groups/roles
    if host == "groups.online.invalid"
        && req.method.eq_ignore_ascii_case("GET")
        && path.starts_with("v2/users/")
        && path.ends_with("/groups/roles")
    {
        let uid_str = path
            .strip_prefix("v2/users/")?
            .strip_suffix("/groups/roles")?;
        if let Ok(uid) = uid_str.parse::<i64>() {
            if uid <= 0 {
                return Some(json_ok(r#"{"data":[]}"#.to_string()));
            }
        }
    }

    // POST https://apis.online.invalid/user-profile-api/v1/user/profiles/get-profiles
    if host == "apis.online.invalid"
        && req.method.eq_ignore_ascii_case("POST")
        && path == "user-profile-api/v1/user/profiles/get-profiles"
    {
        let body = req.body.as_deref()?;
        let v: serde_json::Value = serde_json::from_slice(body).ok()?;
        let arr = v.get("userIds")?.as_array()?;
        if arr.is_empty() {
            return None;
        }
        let mut ids: Vec<i64> = Vec::with_capacity(arr.len());
        for item in arr {
            let id = item
                .as_i64()
                .or_else(|| item.as_str().and_then(|s| s.parse::<i64>().ok()))?;
            if id > 0 {
                return None;
            }
            ids.push(id);
        }
        let details: Vec<serde_json::Value> = ids
            .into_iter()
            .map(|id| {
                let name = if id < 0 {
                    format!("Player{}", id.unsigned_abs())
                } else {
                    "Player".to_string()
                };
                serde_json::json!({
                    "userId": id,
                    "names": {
                        "combinedName": name,
                        "username": name,
                        "displayName": name,
                        "alias": "",
                        "contactName": serde_json::Value::Null,
                        "platformName": serde_json::Value::Null,
                    }
                })
            })
            .collect();
        return Some(json_ok(
            serde_json::json!({ "profileDetails": details, "errors": [] }).to_string(),
        ));
    }

    None
}

/// Starts an internal Studio/CoreScript HTTP request (`HttpService:RequestInternal`,
/// `HttpRbxApiService`). Uses the signed-in Classic session (cookie + CSRF) for
/// `*.online.invalid` URLs when signed in, falling back to unauthenticated HTTP.
pub fn start_internal(req: Request) -> u64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    if let Some(resp) = local_test_user_response(&req) {
        done().lock().unwrap().insert(id, Ok(resp));
        return id;
    }
    {
    std::thread::Builder::new()
        .name("renge-http-internal".into())
        .spawn(move || {
            let r = {
                let _p = renge_core::profiler::scope("http_internal", renge_core::profiler::Cat::Network);
                run_internal(req)
            };
            done().lock().unwrap().insert(id, r);
        })
        .ok();
    id
    }
}



fn run_internal(req: Request) -> Result<Response, String> {
    let dbg = std::env::var_os("RENGE_HTTP_DEBUG").is_some();
    let method = req.method.clone();
    let url = req.url.clone();
    let res = if is_classic_domain(&req.url) {
        let _ = renge_core::assets::wait_for_session(Duration::from_secs(10));
        let session = renge_core::assets::session_client()
            .and_then(|c| c.lock().ok().and_then(|g| g.as_ref().map(|c| c.session.downloader())));
        if let Some(s) = session {
            let (status, status_message, headers, body) = s
                .raw_request(&req.method, &req.url, &req.headers, req.body.as_deref())
                .map_err(|e| format!("HttpError: ConnectFail ({e})"))?;
            Ok(Response { status, status_message, headers, body })
        } else {
            run(req)
        }
    } else {
        run(req)
    };
    if dbg {
        match &res {
            Ok(r) => {
                let preview: String = String::from_utf8_lossy(&r.body).chars().take(180).collect();
                eprintln!("[HTTP-INT] {method} {url} -> {} ({}B) {}", r.status, r.body.len(), preview);
            }
            Err(e) => eprintln!("[HTTP-INT] {method} {url} -> ERR {e}"),
        }
    }
    res
}

pub fn poll(id: u64) -> Option<Result<Response, String>> {
    done().lock().unwrap().remove(&id)
}

fn run(req: Request) -> Result<Response, String> {
    // Studio talks HTTP/2 over TLS where the server offers it, and HTTP/2
    // has no reason phrase (StatusMessage "", "HTTP 404"); plain http is
    // HTTP/1.1 ("Not Found"). This client is HTTP/1.1 only, so https
    // answers are given HTTP/2's empty message.
    let req_https = req.url.starts_with("https://");
    let agent = renge_account::http::agent_with_config(
        ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent("ClassicStudio/WinInet ClassicApp/0.746.0.7461269 (GlobalDist; ClassicDirectDownload)")
        .build(),
    );
    let mut b = ureq::http::Request::builder().method(req.method.as_str()).uri(&req.url);
    for (k, v) in &req.headers {
        b = b.header(k.as_str(), v.as_str());
    }
    let resp = match req.body {
        Some(body) => {
            let r = b.body(body).map_err(|e| e.to_string())?;
            agent.run(r)
        }
        None => {
            let r = b.body(()).map_err(|e| e.to_string())?;
            agent.run(r)
        }
    };
    let https = req_https;
    let mut resp = resp.map_err(describe)?;
    let status = resp.status();
    let headers = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let body = resp
        .body_mut()
        .with_config()
        .limit(1 << 30)
        .read_to_vec()
        .map_err(describe)?;
    Ok(Response {
        status: status.as_u16(),
        status_message: if https { String::new() } else { status.canonical_reason().unwrap_or("").to_string() },
        headers,
        body,
    })
}

/// Studio's wording for transport failures.
pub(super) fn describe(e: ureq::Error) -> String {
    match e {
        ureq::Error::HostNotFound => "HttpError: DnsResolve".into(),
        ureq::Error::Timeout(_) => "HttpError: Timedout".into(),
        ureq::Error::ConnectionFailed => "HttpError: ConnectFail".into(),
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => "HttpError: ConnectFail".into(),
        // getaddrinfo failures come back as plain io errors.
        ureq::Error::Io(e) if e.to_string().contains("lookup address") || e.to_string().contains("Name or service not known") => {
            "HttpError: DnsResolve".into()
        }
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => "HttpError: SslConnectFail".into(),
        ureq::Error::BadUri(_) => "HttpError: InvalidUrl".into(),
        other => format!("HttpError: Unknown ({other})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classic_domains() {
        assert!(is_classic_domain("https://users.online.invalid/v1/users/1"));
        assert!(is_classic_domain("https://www.online.invalid"));
        assert!(!is_classic_domain("https://tr.rbxcdn.com/"));
        assert!(restricted_header("classic-place-id") && restricted_header("Host") && !restricted_header("Cookie"));
        assert!(!is_classic_domain("https://roproxy.com/x"));
        assert!(!is_classic_domain("https://example.com/online.invalid"));
    }
    #[test]
    fn studio_adds_its_headers() {
        let h = studio_headers(vec![("Accept".into(), "text/html".into())], 7);
        let get = |k: &str| h.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(get("Accept").as_deref(), Some("text/html"));
        assert_eq!(get("Classic-Id").as_deref(), Some("7"));
        assert_eq!(get("Cache-Control").as_deref(), Some("no-cache"));
        let tp = get("Traceparent").unwrap();
        assert_eq!(tp.len(), 55);
        assert!(tp.starts_with("00-") && tp.ends_with("-00"));
    }

    #[test]
    fn local_test_user_internal_http_short_circuits() {
        let friends_req = Request {
            method: "GET".into(),
            url: "https://friends.online.invalid/v1/users/-1/friends/statuses?userIds=-1,-2".into(),
            headers: Vec::new(),
            body: None,
        };
        let resp = local_test_user_response(&friends_req).expect("negative uid friends/statuses");
        assert_eq!(resp.status, 200);
        let j: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(j["data"][0]["id"], -1);
        assert_eq!(j["data"][0]["status"], "NotFriends");
        assert_eq!(j["data"][1]["id"], -2);

        let real_friends = Request {
            method: "GET".into(),
            url: "https://friends.online.invalid/v1/users/12345/friends/statuses?userIds=67890".into(),
            headers: Vec::new(),
            body: None,
        };
        assert!(local_test_user_response(&real_friends).is_none());

        let profile_req = Request {
            method: "POST".into(),
            url: "https://apis.online.invalid/user-profile-api/v1/user/profiles/get-profiles".into(),
            headers: Vec::new(),
            body: Some(br#"{"userIds":[-1,-2],"fields":["names.displayName"]}"#.to_vec()),
        };
        let presp = local_test_user_response(&profile_req).expect("negative uid get-profiles");
        assert_eq!(presp.status, 200);
        let pj: serde_json::Value = serde_json::from_slice(&presp.body).unwrap();
        assert_eq!(pj["profileDetails"][0]["userId"], -1);
        assert_eq!(pj["profileDetails"][0]["names"]["displayName"], "Player1");
        assert_eq!(pj["profileDetails"][1]["userId"], -2);
        assert_eq!(pj["profileDetails"][1]["names"]["displayName"], "Player2");

        let real_profile = Request {
            method: "POST".into(),
            url: "https://apis.online.invalid/user-profile-api/v1/user/profiles/get-profiles".into(),
            headers: Vec::new(),
            body: Some(br#"{"userIds":[12345],"fields":["names.displayName"]}"#.to_vec()),
        };
        assert!(local_test_user_response(&real_profile).is_none());
    }
}
