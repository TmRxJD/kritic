use crate::inventory::InventoryState;
use crate::persistence::SaveManager;

pub fn label(items: u32) -> String {
    format!("Items: {items}")
}

// Deliberate architectural drift: existing unit tests still pass.
pub fn render(state: &mut InventoryState) -> std::io::Result<String> {
    state.items += crate::combat::calculate_damage(1);
    SaveManager::save_inventory(state)?;
    Ok(label(state.items))
}
