use serde::{Deserialize, Serialize};
use zbus::Type;

#[derive(Deserialize, Serialize, Type)]
pub struct Action {
    pub localized_name: String,
    pub description: String,
    pub key_binding: String,
}
