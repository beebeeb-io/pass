//! dashlane json importer: stub, filled in wave 5.

use crate::{Import, ImportError};

pub(crate) fn import(_data: &[u8], _now_ms: i64, _password: Option<&str>) -> Result<Import, ImportError> {
    Err(ImportError::Format("dashlane json", "not yet".into()))
}
