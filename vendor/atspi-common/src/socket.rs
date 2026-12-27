use crate::object_ref::ObjectRefOwned;

#[zbus::proxy(
	interface = "org.a11y.atspi.Socket",
	default_path = "/org/a11y/atspi/accessible/root",
	default_service = "org.a11y.atspi.Registry"
)]
pub trait Socket {
	fn embed(&self, plug: &(&str, zbus::ObjectPath<'_>)) -> zbus::Result<ObjectRefOwned>;

	fn embedded(&self, path: zbus::ObjectPath<'_>) -> zbus::Result<()>;

	fn unembed(&self, plug: &(&str, zbus::ObjectPath<'_>)) -> zbus::Result<()>;
}
