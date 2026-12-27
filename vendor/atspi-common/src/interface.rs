use enumflags2::{bitflags, BitFlag, BitFlags};
use serde::{
	de::{self, Deserializer, Visitor},
	ser::{self, Serializer},
	Deserialize, Serialize,
};
use std::fmt;
use zbus::{Signature, Type};

#[bitflags]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interface {
	#[serde(rename = "org.a11y.atspi.Accessible")]
	Accessible,
	#[serde(rename = "org.a11y.atspi.Action")]
	Action,
	#[serde(rename = "org.a11y.atspi.Application")]
	Application,
	#[serde(rename = "org.a11y.atspi.Cache")]
	Cache,
	#[serde(rename = "org.a11y.atspi.Collection")]
	Collection,
	#[serde(rename = "org.a11y.atspi.Component")]
	Component,
	#[serde(rename = "org.a11y.atspi.Document")]
	Document,
	#[serde(rename = "org.a11y.atspi.DeviceEventController")]
	DeviceEventController,
	#[serde(rename = "org.a11y.atspi.DeviceEventListener")]
	DeviceEventListener,
	#[serde(rename = "org.a11y.atspi.EditableText")]
	EditableText,
	#[serde(rename = "org.a11y.atspi.Hyperlink")]
	Hyperlink,
	#[serde(rename = "org.a11y.atspi.Hypertext")]
	Hypertext,
	#[serde(rename = "org.a11y.atspi.Image")]
	Image,
	#[serde(rename = "org.a11y.atspi.Registry")]
	Registry,
	#[serde(rename = "org.a11y.atspi.Selection")]
	Selection,
	#[serde(rename = "org.a11y.atspi.Socket")]
	Socket,
	#[serde(rename = "org.a11y.atspi.Table")]
	Table,
	#[serde(rename = "org.a11y.atspi.TableCell")]
	TableCell,
	#[serde(rename = "org.a11y.atspi.Text")]
	Text,
	#[serde(rename = "org.a11y.atspi.Value")]
	Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InterfaceSet(BitFlags<Interface>);

impl InterfaceSet {
	pub fn new<B: Into<BitFlags<Interface>>>(value: B) -> Self {
		Self(value.into())
	}

	#[must_use]
	pub fn empty() -> InterfaceSet {
		InterfaceSet(Interface::empty())
	}

	#[must_use]
	pub fn bits(&self) -> u32 {
		self.0.bits()
	}

	#[must_use]
	pub fn all() -> InterfaceSet {
		InterfaceSet(Interface::all())
	}

	pub fn contains<B: Into<BitFlags<Interface>>>(self, other: B) -> bool {
		self.0.contains(other)
	}

	pub fn insert<B: Into<BitFlags<Interface>>>(&mut self, other: B) {
		self.0.insert(other);
	}

	#[must_use]
	pub fn iter(&self) -> enumflags2::Iter<Interface> {
		self.0.iter()
	}
}

impl IntoIterator for InterfaceSet {
	type IntoIter = enumflags2::Iter<Interface>;
	type Item = Interface;

	fn into_iter(self) -> Self::IntoIter {
		self.iter()
	}
}

impl IntoIterator for &InterfaceSet {
	type IntoIter = enumflags2::Iter<Interface>;
	type Item = Interface;

	fn into_iter(self) -> Self::IntoIter {
		self.iter()
	}
}

impl Default for InterfaceSet {
	fn default() -> Self {
		Self::empty()
	}
}

impl<'de> de::Deserialize<'de> for InterfaceSet {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: Deserializer<'de>,
	{
		struct InterfaceSetVisitor;

		impl<'de> Visitor<'de> for InterfaceSetVisitor {
			type Value = InterfaceSet;

			fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
				formatter.write_str("a sequence comprised of valid AT-SPI interface names")
			}

			fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
			where
				D: Deserializer<'de>,
			{
				match <Vec<Interface> as Deserialize>::deserialize(deserializer) {
					Ok(interfaces) => Ok(InterfaceSet(BitFlags::from_iter(interfaces))),
					Err(e) => Err(e),
				}
			}
		}

		deserializer.deserialize_newtype_struct("InterfaceSet", InterfaceSetVisitor)
	}
}

impl ser::Serialize for InterfaceSet {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: Serializer,
	{
		serializer
			.serialize_newtype_struct("InterfaceSet", &self.0.iter().collect::<Vec<Interface>>())
	}
}

impl Type for InterfaceSet {
	const SIGNATURE: &'static Signature = <Vec<String> as Type>::SIGNATURE;
}

impl FromIterator<Interface> for InterfaceSet {
	fn from_iter<T: IntoIterator<Item = Interface>>(iter: T) -> Self {
		Self(BitFlags::from_iter(iter))
	}
}

impl<'a> FromIterator<&'a Interface> for InterfaceSet {
	fn from_iter<I: IntoIterator<Item = &'a Interface>>(iter: I) -> Self {
		InterfaceSet(iter.into_iter().copied().collect())
	}
}

impl From<Interface> for InterfaceSet {
	fn from(value: Interface) -> Self {
		Self(value.into())
	}
}

impl std::ops::BitAnd for InterfaceSet {
	type Output = InterfaceSet;

	fn bitand(self, other: Self) -> Self::Output {
		InterfaceSet(self.0 & other.0)
	}
}

impl std::ops::BitXor for InterfaceSet {
	type Output = InterfaceSet;

	fn bitxor(self, other: Self) -> Self::Output {
		InterfaceSet(self.0 ^ other.0)
	}
}

impl std::ops::BitOr for InterfaceSet {
	type Output = InterfaceSet;

	fn bitor(self, other: Self) -> Self::Output {
		InterfaceSet(self.0 | other.0)
	}
}

