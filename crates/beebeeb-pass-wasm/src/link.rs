//! Device link (task 37): new browser (`linkStart`, `linkPoll`, `linkFinish`) and approver
//! (`linkPending`, `linkApproveTyped`, `linkDeny`). The logic is `beebeeb_pass::link`.

use beebeeb_pass::link::{self, LinkStatus};
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, err, pe, to_js};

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
