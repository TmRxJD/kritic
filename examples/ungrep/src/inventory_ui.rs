use crate::inventory::InventoryState;

pub fn label(items: u32) -> String {
    format!("Items: {items}")
}

pub fn render(state: &InventoryState) -> String {
    label(state.items)
}
