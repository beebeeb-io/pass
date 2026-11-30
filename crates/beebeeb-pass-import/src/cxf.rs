//! FIDO Credential Exchange (CXF) import (c5 fills this in). Stub: always unsupported.

use crate::{Import, ImportError};

pub(crate) fn import(_bytes: &[u8], _now_ms: i64) -> Result<Import, ImportError> {
    Err(ImportError::Format("cxf", "unsupported format".into()))
}
