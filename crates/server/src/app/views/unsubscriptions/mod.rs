pub mod create;
pub mod show;

pub enum Scope {
    User { notification: String },
    EmailSubscription { display_name: String },
}
