-- Backfill missing loot_groups drop rates for Sea of Drowned Love (Dahuta) rare boss drops.
--
-- In 1.2 compact.sqlite3, both boss loot packs define a single rare item in group 1 with
-- drop_rate = 10000000 (100% weight within group 1), but have no corresponding loot_groups
-- row, so LootPack::generate_pack_v2 defaults group_rate to 1.0 (100% every kill):
--   * pack 8192 (NPC 13310 Dahuta 10-man): group 1 = item 30878 (Fusciafin / 이지의 딸).
--     10.x zone DB preserves the original loot_groups row (id=2866, drop_rate=125000 = 1.25%).
--   * pack 9612 (NPC 13712 Dahuta 5-man):  group 1 = item 28979 (Arcadian Seafoam / 고요한 바다의 포말).
--     10.x zone DB has identical loots row and loot_groups drop_rate=100000 (1.00%), matching
--     1.2's own Abyssal Supply Chest pack 8017 group 3 (id=817, drop_rate=100000 = 1.00%).
--
-- Idempotent: every INSERT checks NOT EXISTS on (pack_id, group_no).

BEGIN;

INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000123, 8192, 1, 125000, 0
WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 8192 AND `group_no` = 1);

INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000124, 9612, 1, 100000, 0
WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9612 AND `group_no` = 1);

COMMIT;
