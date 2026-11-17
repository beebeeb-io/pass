#![allow(unused_variables, clippy::too_many_arguments)]
//! Sign in on a new browser by approval from a signed-in device (QR + typed code), core `device_link`.
use serde::{Deserialize, Serialize};

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

/// The new device's start: the QR is one SVG path string (`qrcode`, no image features).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkStart {
    pub link_id: String,
    pub qr_svg_path: String,
    pub size: u32,
    /// Short code to type on the approving device.
    pub code: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkStatus {
    Waiting,
    Approved,
    Denied,
    Expired,
}

/// A request waiting for this (approving) device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingLink {
    pub link_id: String,
    pub device_name: String,
    pub created_at: i64,
}

/// New device: registers the link request.
pub async fn link_start<D: HttpDriver>(driver: &D, device_name: &str) -> Result<LinkStart, PassError> {
    todo!("pass-web-37")
}

pub async fn link_poll<D: HttpDriver>(driver: &D, link_id: &str) -> Result<LinkStatus, PassError> {
    todo!("pass-web-37")
}

/// New device, after approval: opens the delivered key with the password; returns the `sealed` blob.
pub async fn link_finish<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    link_id: &str,
    password: &str,
) -> Result<Vec<u8>, PassError> {
    todo!("pass-web-37")
}

/// Approver: pending requests for this account.
pub async fn link_pending<D: HttpDriver>(driver: &D) -> Result<Vec<PendingLink>, PassError> {
    todo!("pass-web-63")
}

/// Approver: approves after the user typed the new device's `code`.
pub async fn link_approve_typed<D: HttpDriver>(
    auth: &AuthSession<D>,
    link_id: &str,
    code: &str,
) -> Result<(), PassError> {
    todo!("pass-web-63")
}

pub async fn link_deny<D: HttpDriver>(driver: &D, link_id: &str) -> Result<(), PassError> {
    todo!("pass-web-63")
}
