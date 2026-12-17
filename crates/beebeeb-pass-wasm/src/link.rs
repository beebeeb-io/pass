//! Device link (task 37): new browser (`linkStart`, `linkPoll`, `linkFinish`) and approver
//! (`linkPending`, `linkApproveTyped`, `linkDeny`). The logic is `beebeeb_pass::link`.

use beebeeb_pass::link::{self, LinkStatus};
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, err, pe, to_js};

fn claim_js(i: &link::LinkRequestInfo) -> Result<JsValue, JsError> {
    to_js(&serde_json::json!({
        "linkId": i.link_id, "deviceName": i.device_name, "createdAt": i.created_at,
        "expiresAt": i.expires_at, "country": i.country,
    }))
}

#[wasm_bindgen]
impl PassSession {
    /// New browser: `{linkId, qrSvgPath, size, code}`. `qrSvgPath` is one SVG path string in a
    /// `size` x `size` module box (quiet zone included): draw it with DOM nodes.
    #[wasm_bindgen(js_name = linkStart)]
    pub async fn link_start(&self, device_name: &str) -> Result<JsValue, JsError> {
        let s = link::link_start(&self.driver, device_name)
            .await
            .map_err(pe)?;
        let o = js_sys::Object::new();
        let set = |k: &str, v: JsValue| {
            js_sys::Reflect::set(&o, &k.into(), &v)
                .map(|_| ())
                .map_err(|e| err(format!("{e:?}")))
        };
        set("linkId", s.link_id.into())?;
        set("qrSvgPath", s.qr_svg_path.into())?;
        set("size", s.size.into())?;
        set("code", s.code.into())?;
        Ok(o.into())
    }

    /// `"waiting" | "approved" | "denied" | "expired"`. A wrong code rejects.
    #[wasm_bindgen(js_name = linkPoll)]
    pub async fn link_poll(&self, link_id: &str) -> Result<String, JsError> {
        let st = link::link_poll(&self.driver, link_id).await.map_err(pe)?;
        Ok(match st {
            LinkStatus::Waiting => "waiting",
            LinkStatus::Approved => "approved",
            LinkStatus::Denied => "denied",
            LinkStatus::Expired => "expired",
        }
        .into())
    }

    /// After `"approved"`: seals the delivered master key under `password` (the blob for `unlockSealed`
    /// and the key store) and unlocks this session.
    #[wasm_bindgen(js_name = linkFinish)]
    pub async fn link_finish(&mut self, link_id: &str, password: &str) -> Result<Vec<u8>, JsError> {
        let sealed = link::link_finish(&mut self.auth, link_id, password)
            .await
            .map_err(pe)?;
        let _ = link::link_ack(&self.driver, link_id).await;
        Ok(sealed)
    }

    /// New browser that never signed in: `{linkId, qrSvgPath, size, code, pairingCode}`, no session needed.
    #[wasm_bindgen(js_name = linkStartAnon)]
    pub async fn link_start_anon(&self, device_name: &str) -> Result<JsValue, JsError> {
        let s = link::link_start_anon(&self.driver, device_name)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({
            "linkId": s.link_id, "qrSvgPath": s.qr_svg_path, "size": s.size, "code": s.code,
            "pairing_code": s.pairing_code, "pairingCode": s.pairing_code,
        }))
    }

    /// The short code both screens show once the approver answered; `undefined` before.
    #[wasm_bindgen(js_name = linkShortCode)]
    pub fn link_short_code(&self, link_id: &str) -> Option<String> {
        link::link_short_code(link_id)
    }

    /// After `"approved"` on an anonymous link: adopts the minted session and seals the key for this
    /// device only under `deviceSecret`.
    #[wasm_bindgen(js_name = linkFinishDevice)]
    pub async fn link_finish_device(
        &mut self,
        link_id: &str,
        device_secret: &[u8],
    ) -> Result<Vec<u8>, JsError> {
        link::link_finish_device(&mut self.auth, link_id, device_secret)
            .await
            .map_err(pe)
    }

    /// Approver of an anonymous link: `{deviceName, shortCode}` to compare, or `null` while the new
    /// device has not answered. Then `linkApproveTyped` approves.
    #[wasm_bindgen(js_name = linkAnonReview)]
    pub async fn link_anon_review(&self, link_id: &str, code: &str) -> Result<JsValue, JsError> {
        match link::link_anon_review_session(&self.auth, link_id, code)
            .await
            .map_err(pe)?
        {
            Some(r) => to_js(
                &serde_json::json!({ "deviceName": r.device_name, "shortCode": r.short_code }),
            ),
            None => Ok(JsValue::NULL),
        }
    }

    /// Approver of an anonymous link, from what its QR says (`beebeeb-link:v2:…`): proves the account key,
    /// finds the link and answers its PAKE message with the typed `code`. `{linkId, deviceName, createdAt}`;
    /// then poll `linkAnonReview` and approve with `linkApproveTyped`.
    #[wasm_bindgen(js_name = linkClaimBySession)]
    pub async fn link_claim_by_session(
        &self,
        scanned: &str,
        code: &str,
    ) -> Result<JsValue, JsError> {
        let i = link::link_claim_by_session(&self.auth, scanned, code)
            .await
            .map_err(pe)?;
        claim_js(&i)
    }

    /// [`linkClaimBySession`] for a link found by the pairing code its new device shows (`XXXXX-XXXXX`).
    #[wasm_bindgen(js_name = linkClaimByCode)]
    pub async fn link_claim_by_code(&self, pairing: &str, code: &str) -> Result<JsValue, JsError> {
        let i = link::link_claim_by_code(&self.auth, pairing, code)
            .await
            .map_err(pe)?;
        claim_js(&i)
    }

    /// Approver: `[{linkId, deviceName, createdAt}]`.
    #[wasm_bindgen(js_name = linkPending)]
    pub async fn link_pending(&self) -> Result<JsValue, JsError> {
        let rows = link::link_pending(&self.driver).await.map_err(pe)?;
        to_js(
            &rows
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "linkId": r.link_id, "deviceName": r.device_name, "createdAt": r.created_at,
                    })
                })
                .collect::<Vec<_>>(),
        )
    }

    /// Approver: rejects with `link_waiting` until the new device answered (call again shortly),
    /// `confirmation_failed` on a wrong code.
    #[wasm_bindgen(js_name = linkApproveTyped)]
    pub async fn link_approve_typed(&self, link_id: &str, code: &str) -> Result<(), JsError> {
        link::link_approve_typed(&self.auth, link_id, code)
            .await
            .map_err(pe)
    }

    /// New browser: abandons a link and drops its state (an approved master key included).
    #[wasm_bindgen(js_name = linkCancel)]
    pub fn link_cancel(&self, link_id: &str) {
        link::link_cancel(link_id)
    }

    #[wasm_bindgen(js_name = linkDeny)]
    pub async fn link_deny(&self, link_id: &str) -> Result<(), JsError> {
        link::link_deny(&self.driver, link_id).await.map_err(pe)
    }
}
