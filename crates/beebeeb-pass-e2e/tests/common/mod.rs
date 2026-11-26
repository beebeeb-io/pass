//! Shared by e2e.rs and offline_signup.rs: the code mail from the stack's Mailpit.
#![allow(dead_code)]

pub fn mail_code(mailpit: &str, len: usize) -> String {
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let out = std::process::Command::new("curl")
            .args([
                "-s",
                "-m",
                "3",
                &format!("{mailpit}/api/v1/messages?limit=1"),
            ])
            .output()
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        if let Some(id) = v["messages"][0]["ID"].as_str() {
            let m = std::process::Command::new("curl")
                .args(["-s", "-m", "3", &format!("{mailpit}/api/v1/message/{id}")])
                .output()
                .unwrap();
            let m: serde_json::Value = serde_json::from_slice(&m.stdout).unwrap_or_default();
            let text = m["Text"].as_str().unwrap_or("");
            let b = text.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i].is_ascii_digit() {
                    let j = (i..b.len())
                        .find(|&k| !b[k].is_ascii_digit())
                        .unwrap_or(b.len());
                    if j - i == len {
                        return text[i..j].to_string();
                    }
                    i = j;
                } else {
                    i += 1;
                }
            }
        }
    }
    panic!("no code mail");
}
