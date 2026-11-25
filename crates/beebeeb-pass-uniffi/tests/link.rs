//! Device-link exports against a routing fake host: the requests on the wire and the poll answers.

use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;

type LogRow = (String, String, Option<String>);

#[derive(Clone, Default)]
struct Host {
    log: Arc<Mutex<Vec<LogRow>>>,
    result: Arc<Mutex<String>>,
}

impl HttpFetch for Host {
    fn request(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        self.log.lock().unwrap().push((m.clone(), p.clone(), b));
        let body = if p.ends_with("/result") {
            format!(r#"{{"status":"{}"}}"#, self.result.lock().unwrap())
        } else if p.contains("/pake") {
            r#"{"status":"waiting"}"#.to_string()
        } else {
            "{}".to_string()
        };
        Ok(HttpReply { status: 200, body })
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        _h: std::collections::HashMap<String, String>,
    ) -> Result<HttpReply, FetchError> {
        self.request(m, p, b, t)
    }
    fn request_bytes(
        &self,
        _m: String,
        _p: String,
        _b: Option<Vec<u8>>,
        _ct: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        Ok(HttpBytesReply {
            status: 200,
            body: vec![],
        })
    }
}

#[test]
fn start_poll_cancel_follow_the_wire_and_survive_thread_changes() {
    let host = Host::default();
    let s = PassSession::signed_out(Arc::new(host.clone()));
    let started: serde_json::Value =
        serde_json::from_str(&s.clone().link_start("iPhone".into()).unwrap()).unwrap();
    let id = started["link_id"].as_str().unwrap().to_string();
    assert!(!id.is_empty());
    assert!(started["qr_svg_path"].as_str().unwrap().starts_with('M'));
    assert!(started["size"].as_u64().unwrap() > 20);
    let code = started["code"].as_str().unwrap();
    assert_eq!(code.len(), 9, "XXXX-XXXX: {code}");
    assert_eq!(code.as_bytes()[4], b'-');
    {
        let log = host.log.lock().unwrap();
        assert_eq!(log[0].0, "POST");
        assert!(log[0].1.ends_with("/v1/devices/link/start"));
        assert!(log[0].2.as_deref().unwrap().contains("iPhone"));
    }

    // Poll from another thread than the start.
    *host.result.lock().unwrap() = "pending".into();
    let (s2, id2) = (s.clone(), id.clone());
    let st = std::thread::spawn(move || s2.link_poll(id2).unwrap())
        .join()
        .unwrap();
    assert_eq!(st, "waiting");

    *host.result.lock().unwrap() = "denied".into();
    assert_eq!(s.clone().link_poll(id.clone()).unwrap(), "denied");

    *host.result.lock().unwrap() = "pending".into();
    let again: serde_json::Value =
        serde_json::from_str(&s.clone().link_start("iPhone".into()).unwrap()).unwrap();
    let id3 = again["link_id"].as_str().unwrap().to_string();
    s.clone().link_cancel(id3.clone());
    assert!(s.clone().link_poll(id3).is_err(), "cancelled link is gone");
}
