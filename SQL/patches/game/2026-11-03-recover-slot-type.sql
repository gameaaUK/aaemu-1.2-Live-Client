-- Incident recovery: re-running SQL/updates (which contains one-shot data-migration
-- scripts) re-converted already-converted data and zeroed `slot_type` in `items` and
-- `item_containers` (the 2024-10-30 files recreate the column with DEFAULT 0).
-- The true pre-incident values were not recoverable from the row-based binlog (the
-- destructive step was a DROP+ADD with DEFAULT 0, not an UPDATE).
-- Values rebuilt from surviving evidence instead:
--   - container_type in item_containers (EquipmentContainer -> 1, ItemContainer -> 2)
--   - ItemContainer rows with size -1 are bag/trade-pack containers, which the server
--     classifies as System (255) — matching PORTING.md's "System escrow and backpack"
--   - items inherit their container's slot_type
-- No live auction/mail/trade links existed at the time, so no further distinction was needed.
START TRANSACTION;
UPDATE `item_containers` SET `slot_type` = 1 WHERE `container_type` = 'EquipmentContainer';
UPDATE `item_containers` SET `slot_type` = 255 WHERE `container_type` = 'ItemContainer' AND `container_size` = -1;
UPDATE `item_containers` SET `slot_type` = 2 WHERE `container_type` = 'ItemContainer' AND `container_size` >= 0;
UPDATE `items` i JOIN `item_containers` c ON i.container_id = c.container_id
SET i.slot_type = c.slot_type;
COMMIT;
