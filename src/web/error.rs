use leptos::prelude::*;

use crate::dto::AppError;

impl FromServerFnError for AppError {
    type Encoder = leptos::server_fn::codec::JsonEncoding;

    fn from_server_fn_error(value: ServerFnErrorErr) -> Self {
        Self::new(value.to_string())
    }
}
