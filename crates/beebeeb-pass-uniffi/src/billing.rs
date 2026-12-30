//! Apple in-app purchase calls. Mirrors the core `billing` module; the app never builds these requests itself.

use beebeeb_pass::billing;

use std::sync::Arc;

use crate::driver::{HttpFetch, NativeDriver};
use crate::session::PassSession;
use crate::{block_on, PassFfiError};

type R<T> = Result<T, PassFfiError>;

/// The plan catalog (`GET /v1/billing/plans`, public) as JSON, read by core's offers (plans with their
/// store product ids, `default_plan`). Works signed out; feed it to `offers_merge`.
#[uniffi::export]
pub fn billing_catalog(fetch: Arc<dyn HttpFetch>) -> R<String> {
    let driver = NativeDriver::new(fetch);
    Ok(block_on(billing::catalog(&driver))?)
}

/// Today's catalog built in (starter 100 GB, basic 200 GB, pro 1 TB, default basic), same JSON shape.
#[uniffi::export]
pub fn default_catalog() -> String {
    billing::default_catalog()
}

/// Core's merge of a catalog with the store's products: `catalog_json` from `billing_catalog`,
/// `default_catalog` or the app's cache; `source` is `default`, `cache` or `server`; `app` is `pass-ios`;
/// `store_products_json` is a JSON array of `{product_id, price, currency, display_price, trial_days}`.
/// Returns the Offers JSON (plans, periods, prices, savings).
#[uniffi::export]
pub fn offers_merge(
    catalog_json: String,
    source: String,
    app: String,
    store_products_json: String,
) -> R<String> {
    Ok(billing::merge_offers(
        &catalog_json,
        &source,
        &app,
        &store_products_json,
    )?)
}

#[uniffi::export]
impl PassSession {
    /// The UUID to pass to StoreKit's `.appAccountToken` (`GET /v1/billing/apple/account-token`).
    pub fn apple_account_token(&self) -> R<String> {
        let g = self.g();
        Ok(block_on(billing::account_token(&g.driver))?)
    }

    /// The plan and who bills it (`GET /v1/account/plan`) as JSON: plan, billing_source (the server's value: apple, web, none, or one added later),
    /// apple_product_id, renews, expires_at, billing_retry (Apple could not collect and still tries).
    /// The request runs beside the session: an unlock, a read or a lock does not wait for it.
    pub fn apple_plan_state(&self) -> R<String> {
        let driver = {
            let g = self.g();
            g.driver.until(g.over.clone())
        };
        Ok(block_on(beebeeb_pass::account::plan_state(&driver))?)
    }

    /// Hands Apple's signed transaction (`jwsRepresentation`) to the server. Ok only when the server accepted it;
    /// a 409 `managed_on_web` comes back as a failure whose text contains `managed_on_web`.
    pub fn apple_submit_transaction(&self, jws: String) -> R<()> {
        let g = self.g();
        block_on(billing::post_transaction(&g.driver, &jws))?;
        Ok(())
    }
}
