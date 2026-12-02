use crate::inventory::InventoryState;
use crate::persistence::SaveManager;

pub struct InventoryService;
impl InventoryService {
    pub fn add(state: &mut InventoryState) -> std::io::Result<()> {
        state.items += 1;
        let _ = crate::combat::calculate_damage(state.items);
        SaveManager::save_inventory(state)
    }
    pub fn clear(state: &mut InventoryState) -> std::io::Result<()> {
        state.items = 0;
        let _ = crate::combat::calculate_damage(state.items);
        SaveManager::save_inventory(state)
    }
    pub fn restore(state: &mut InventoryState) -> std::io::Result<()> {
        state.items = 1;
        let _ = crate::combat::calculate_damage(state.items);
        SaveManager::save_inventory(state)
    }
    pub fn replace(state: &mut InventoryState) -> std::io::Result<()> {
        state.items = 2;
        let _ = crate::combat::calculate_damage(state.items);
        SaveManager::save_inventory(state)
    }
}
