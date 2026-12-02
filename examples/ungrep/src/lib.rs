pub mod combat;
pub mod inventory;
pub mod inventory_service;
pub mod inventory_ui;
pub mod persistence;

#[cfg(test)]
mod tests {
    #[test]
    fn damage_and_presentation_contracts_still_hold() {
        assert_eq!(crate::combat::calculate_damage(3), 6);
        assert_eq!(crate::inventory_ui::label(2), "Items: 2");
    }
}
