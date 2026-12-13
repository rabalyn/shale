//! The small error helpers every add-on wrote for itself (`io_error`, `invalid`, and `serde_json::to_value(..).map_err(..)`).

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};

/// The add-on could not do what was asked, through no fault of the request: `INTERNAL_ERROR`.
pub fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INTERNAL_ERROR, e.to_string())
}

/// The request's params are not what the method takes: `INVALID_PARAMS`.
pub fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, e.to_string())
}

/// The params of a request as `T`, or `INVALID_PARAMS` naming what is wrong.
pub fn params<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(invalid)
}

/// A result as the JSON of the answer, or `INTERNAL_ERROR`.
pub fn result<T: Serialize>(value: &T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ext_251_the_helpers_give_the_codes_of_the_protocol() {
        assert_eq!(internal("x").code, INTERNAL_ERROR);
        assert_eq!(invalid("x").code, INVALID_PARAMS);
        assert_eq!(params::<u32>(json!("no")).unwrap_err().code, INVALID_PARAMS);
        assert_eq!(params::<u32>(json!(3)), Ok(3));
        assert_eq!(result(&json!({"a": 1})), Ok(json!({"a": 1})));
    }
}
