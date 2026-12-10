use axum::response::Response;

use crate::app::controllers::concerns::settings::export_controller_concern::{send_data, Format};
use crate::error::AppError;
use crate::vendor::action_controller::{parameter_missing, Parameters, UploadedFile};

pub const IMPORT_PARAM: &str = "admin_import";
pub const DATA_PARAM: &str = "admin_import[data]";

pub fn send_export_file(data: String, filename: &str) -> Response {
    send_data(data, filename, Format::Csv.media_type())
}

pub fn accepts_csv(env: &crate::support::action_dispatch::request::RequestEnv) -> bool {
    crate::app::controllers::concerns::settings::export_controller_concern::accepts(
        env,
        Format::Csv,
    )
}

pub fn import_params(params: &Parameters) -> Result<Option<&UploadedFile>, AppError> {
    let file = params.file(DATA_PARAM);
    if file.is_none() && params.get(IMPORT_PARAM).is_none() {
        return Err(parameter_missing(IMPORT_PARAM));
    }
    Ok(file)
}
