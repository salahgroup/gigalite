use crate::{object_ref::ObjectRefOwned, InterfaceSet, ObjectRef, Role, StateSet};
use serde::{Deserialize, Serialize};
use zbus::Type;

#[allow(clippy::module_name_repetitions)]
#[derive(Clone, Debug, Serialize, Deserialize, Type, PartialEq, Eq, Hash)]
pub struct CacheItem {
	pub object: ObjectRefOwned,
	pub app: ObjectRefOwned,
	pub parent: ObjectRefOwned,
	pub index: i32,
	pub children: i32,
	pub ifaces: InterfaceSet,
	pub short_name: String,
	pub role: Role,
	pub name: String,
	pub states: StateSet,
}

impl Default for CacheItem {
	fn default() -> Self {
		Self {
			object: ObjectRefOwned::from_static_str_unchecked(
				":0.0",
				"/org/a11y/atspi/accessible/object",
			),
			app: ObjectRefOwned::from_static_str_unchecked(
				":0.0",
				"/org/a11y/atspi/accessible/application",
			),
			parent: ObjectRefOwned::from_static_str_unchecked(
				":0.0",
				"/org/a11y/atspi/accessible/parent",
			),
			index: 0,
			children: 0,
			ifaces: InterfaceSet::empty(),
			short_name: String::default(),
			role: Role::Invalid,
			name: String::default(),
			states: StateSet::empty(),
		}
	}
}

#[allow(clippy::module_name_repetitions)]
#[derive(Clone, Debug, Serialize, Deserialize, Type, PartialEq, Eq, Hash)]
pub struct LegacyCacheItem {
	pub object: ObjectRefOwned,
	pub app: ObjectRefOwned,
	pub parent: ObjectRefOwned,
	pub children: Vec<ObjectRefOwned>,
	pub ifaces: InterfaceSet,
	pub short_name: String,
	pub role: Role,
	pub name: String,
	pub states: StateSet,
}

impl Default for LegacyCacheItem {
	fn default() -> Self {
		Self {
			object: ObjectRef::from_static_str_unchecked(
				":0.0",
				"/org/a11y/atspi/accessible/object",
			)
			.into(),
			app: ObjectRef::from_static_str_unchecked(
				":0.0",
				"/org/a11y/atspi/accessible/application",
			)
			.into(),
			parent: ObjectRef::from_static_str_unchecked(
				":0.0",
				"/org/a11y/atspi/accessible/parent",
			)
			.into(),
			children: Vec::new(),
			ifaces: InterfaceSet::empty(),
			short_name: String::default(),
			role: Role::Invalid,
			name: String::default(),
			states: StateSet::empty(),
		}
	}
}
