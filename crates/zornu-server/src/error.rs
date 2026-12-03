use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use zornu_core::{store::StoreError, updater::UpdateError, vault::VaultError};

#[derive(Debug)]
pub(crate) struct HttpError(pub StatusCode, pub String);
pub(crate) type HttpResult<T> = Result<T, HttpError>;

impl HttpError {
    pub(crate) fn bad(message: &str) -> Self {
        Self(StatusCode::BAD_REQUEST, message.to_owned())
    }
}

impl From<anyhow::Error> for HttpError {
    fn from(error: anyhow::Error) -> Self {
        let status = match error.downcast_ref::<StoreError>() {
            Some(
                StoreError::UnknownProject
                | StoreError::UnknownDeliverable
                | StoreError::UnknownFeedback
                | StoreError::MissingAsset(_),
            ) => StatusCode::NOT_FOUND,
            Some(StoreError::UnsafePath) => StatusCode::FORBIDDEN,
            Some(
                StoreError::LocalChanges(_)
                | StoreError::ProjectConflict(_)
                | StoreError::ContentConflict(_),
            ) => StatusCode::CONFLICT,
            Some(StoreError::Io(io)) if io.kind() == std::io::ErrorKind::NotFound => {
                StatusCode::NOT_FOUND
            }
            Some(StoreError::Db(_) | StoreError::Sql(_) | StoreError::Io(_)) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            None if matches!(error.downcast_ref::<UpdateError>(), Some(UpdateError::Busy)) => {
                StatusCode::CONFLICT
            }
            None if matches!(
                error.downcast_ref::<VaultError>(),
                Some(VaultError::Expired)
            ) =>
            {
                StatusCode::GONE
            }
            None if matches!(
                error.downcast_ref::<VaultError>(),
                Some(VaultError::Changed)
            ) =>
            {
                StatusCode::CONFLICT
            }
            None if matches!(
                error.downcast_ref::<VaultError>(),
                Some(VaultError::UnknownProvider)
            ) =>
            {
                StatusCode::NOT_FOUND
            }
            _ => StatusCode::BAD_REQUEST,
        };
        Self(status, error.to_string())
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
