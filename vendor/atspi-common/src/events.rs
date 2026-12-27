use serde::{Serialize, Serializer, ser::SerializeMap};
use zbus::{Type, Variant};

#[derive(Debug, Copy, Clone, Type, Default, PartialEq)]
#[zbus(signature = "a{sv}")]
struct Properties;

impl Serialize for Properties {
	fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
		serializer.serialize_map(Some(0))?.end()
	}
}

#[derive(Debug, Serialize, PartialEq, Type)]
pub struct EventBodyBorrowed<'a> {
	pub kind: &'a str,
	pub detail1: i32,
	pub detail2: i32,
	pub any_data: Variant<'a>,
	properties: Properties,
}

impl Default for EventBodyBorrowed<'_> {
	fn default() -> Self {
		Self { kind: "", detail1: 0, detail2: 0, any_data: Variant::new(0_u32), properties: Properties }
	}
}
