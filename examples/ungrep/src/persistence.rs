use crate::inventory::InventoryState;

pub struct SaveManager;
impl SaveManager {
    pub fn save_inventory(state: &InventoryState) -> std::io::Result<()> {
        std::fs::write("inventory.json", state.items.to_string())
    }
}
