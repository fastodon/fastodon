pub mod edit;
pub mod form;
pub mod index;
pub mod new;
pub mod show;
pub mod webhook;

pub const OBJECT_NAME: &str = "webhook";

pub const DOM_CLASS: &str = "webhook";

pub const URL_PLACEHOLDER: &str = "https://";

pub const TEMPLATE_PLACEHOLDER: &str = "{ \"content\": \"Hello {{object.username}}\" }";
