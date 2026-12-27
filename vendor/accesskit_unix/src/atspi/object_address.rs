use atspi_common::ObjectRef;
use serde::{Deserialize, Serialize};
use zbus::{
    names::UniqueName,
    ObjectPath, OwnedObjectPath, OwnedVariant, Type, Variant,
};

const NULL_PATH: &str = "/org/a11y/atspi/null";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, OwnedVariant, Type, Variant)]
pub(crate) struct OwnedObjectAddress {
    bus_name: String,
    path: OwnedObjectPath,
}

impl OwnedObjectAddress {
    pub(crate) fn new(bus_name: &UniqueName, path: OwnedObjectPath) -> Self {
        Self {
            bus_name: bus_name.to_string(),
            path,
        }
    }

    pub(crate) fn null() -> Self {
        Self {
            bus_name: String::new(),
            path: ObjectPath::from_str_unchecked(NULL_PATH).into(),
        }
    }
}

impl<'a> From<ObjectRef<'a>> for OwnedObjectAddress {
    fn from(object: ObjectRef<'a>) -> Self {
        Self {
            bus_name: object.name().map(|s| s.to_string()).unwrap_or_default(),
            path: object.path().to_owned().into(),
        }
    }
}
