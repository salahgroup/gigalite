pub mod bus;
pub mod cache;
pub mod error;
pub mod events;
pub mod interface;
pub mod object_ref;
mod relation_type;
mod role;
pub mod socket;
pub mod state;

pub use cache::CacheItem;
pub use error::AtspiError;
pub use interface::{Interface, InterfaceSet};
pub use object_ref::{ObjectRef, ObjectRefOwned};
pub use relation_type::RelationType;
pub use role::Role;
pub use state::{State, StateSet};

use serde::{Deserialize, Serialize};
use zbus::Type;

pub type Result<T> = std::result::Result<T, AtspiError>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TextSelection {
	start_obj: ObjectRefOwned,
	start_idx: i32,
	end_obj: ObjectRefOwned,
	end_idx: i32,
	start_is_active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[repr(u32)]
pub enum CoordType {
	Screen,
	Window,
	Parent,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize, Type)]
#[repr(u32)]
pub enum ClipType {
	Neither,
	Min,
	Max,
	Both,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize, Type)]
#[repr(u32)]
pub enum Granularity {
	Char,
	Word,
	Sentence,
	Line,
	Paragraph,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum Layer {
	Invalid,
	Background,
	Canvas,
	Widget,
	Mdi,
	Popup,
	Overlay,
	Window,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ScrollType {
	TopLeft,
	BottomRight,
	TopEdge,
	BottomEdge,
	LeftEdge,
	RightEdge,
	Anywhere,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[repr(i32)]
pub enum Politeness {
	#[default]
	None = 0,
	Polite = 1,
	Assertive = 2,
}

impl TryFrom<i32> for Politeness {
	type Error = AtspiError;

	fn try_from(value: i32) -> std::result::Result<Self, Self::Error> {
		match value {
			0 => Ok(Politeness::None),
			1 => Ok(Politeness::Polite),
			2 => Ok(Politeness::Assertive),
			_ => Err(AtspiError::Conversion("Unknown Politeness variant")),
		}
	}
}

