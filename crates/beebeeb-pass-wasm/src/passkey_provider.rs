//! Passkey provider (extension): thin wrappers over `beebeeb_pass::passkey_provider`. TS only moves JSON.

use wasm_bindgen::prelude::*;

use crate::session::{pe, to_js};
use beebeeb_pass::model::Passkey;
use beebeeb_pass::passkey_provider as pk;

/// `{ record: PasskeyRecord, credential: CredentialJSON }` for a WebAuthn create request.
#[wasm_bindgen(js_name = passkeyProviderCreate)]
pub fn passkey_provider_create(
    request_json: &str,
    origin: &str,
    now_ms: f64,
    user_verified: bool,
    backed_up: bool,
) -> Result<JsValue, JsError> {
    let c = pk::create(
        request_json,
        origin,
        now_ms as i64,
        user_verified,
        backed_up,
    )
    .map_err(pe)?;
    to_js(&serde_json::json!({ "record": c.record, "credential": c.credential }))
}

/// `CredentialJSON` (assertion) for a WebAuthn get request, signed with the stored passkey.
#[wasm_bindgen(js_name = passkeyProviderGet)]
pub fn passkey_provider_get(
    record: JsValue,
    request_json: &str,
    origin: &str,
    user_verified: bool,
    backed_up: bool,
) -> Result<JsValue, JsError> {
    let json = js_sys::JSON::stringify(&record).map_err(|e| JsError::new(&format!("{e:?}")))?;
    let json: String = json.into();
    let rec: Passkey =
        serde_json::from_str(&json).map_err(|_| JsError::new("auth: passkey_malformed"))?;
    to_js(&pk::get(&rec, request_json, origin, user_verified, backed_up).map_err(pe)?)
}

/// Whether a page at `origin` may use `rpId` (https or localhost, own host or parent, never a public suffix).
#[wasm_bindgen(js_name = passkeyRpIdAllowed)]
pub fn passkey_rp_id_allowed(rp_id: &str, origin: &str) -> bool {
    pk::rp_id_allowed(rp_id, origin)
}
