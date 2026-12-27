use accesskit_consumer::FullNodeId;
use atspi_common::InterfaceSet;

use crate::{Adapter, Event};

pub trait AdapterCallback {
    fn register_interfaces(&self, adapter: &Adapter, id: FullNodeId, interfaces: InterfaceSet);
    fn unregister_interfaces(&self, adapter: &Adapter, id: FullNodeId, interfaces: InterfaceSet);
    fn emit_event(&self, adapter: &Adapter, event: Event);
}
