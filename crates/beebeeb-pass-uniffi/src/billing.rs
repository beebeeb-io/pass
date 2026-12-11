//! Apple in-app purchase calls. Mirrors the core `billing` module; the app never builds these requests itself.

use beebeeb_pass::billing;

use crate::session::PassSession;
use crate::{block_on, PassFfiError};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// The UUID to pass to StoreKit's `.appAccountToken` (`GET /v1/billing/apple/account-token`).
    pub fn apple_account_token(&self) -> R<String> {
        let g = self.g();
        Ok(block_on(billing::account_token(&g.driver))?)
    }

    /// The plan and who bills it (`GET /v1/account/plan`) as JSON: plan, billing_source (apple | web | none),
    /// apple_product_id, renews, expires_at.
    pub fn apple_plan_state(&self) -> R<String> {
        let g = self.g();
        Ok(block_on(beebeeb_pass::account::plan_state(&g.driver))?)
    }

    /// Hands Apple's signed transaction (`jwsRepresentation`) to the server. Ok only when the server accepted it;
    /// a 409 `managed_on_web` comes back as a failure whose text contains `managed_on_web`.
    pub fn apple_submit_transaction(&self, jws: String) -> R<()> {
        let g = self.g();
        block_on(billing::post_transaction(&g.driver, &jws))?;
        Ok(())
    }
}
