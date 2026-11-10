-- Fix: the Leomorph Cub pet shop cannot complete purchases (DoodadFuncStoreUi missing).
--
-- The three cub shop func groups exist with their purchase funcs and goods prices, but the
-- 1.2 compact data has no DoodadFuncStoreUi rows for them, so the Rust store handler
-- refuses BuyItems ("rejected BuyItems ... without a merchant catalog"). The C# server
-- sold any template without validating a catalog; the Rust port requires one, so without
-- these rows the shop UI (rendered client-side) can never validate a purchase.
--
-- This patch adds the store-UI func + mapping for the three cub shop groups
-- (11362 Browntail, 15304 Blacktail, 15305 Whitetail) and one goods row each for
-- items 23590 (Browntail Cub), 23685 (Blacktail Cub), 23686 (Whitetail Cub) at basic
-- grade. Prices stay as authored (1000c = 10 silver from `items.price`).
-- Idempotent: re-running changes nothing.
PRAGMA foreign_keys = false;
BEGIN;

-- New merchant packs for the cub shop (ids 282-284 are free; current max pack is 281).
INSERT OR IGNORE INTO `merchant_packs` (`id`, `name`, `owner_npc_id`, `kind_id`) VALUES
  (282, 'Leomorph Cub Shop (Browntail)', 0, 0),
  (283, 'Leomorph Cub Shop (Blacktail)', 0, 0),
  (284, 'Leomorph Cub Shop (Whitetail)', 0, 0);

-- Store-UI mappings (ids 16-18 are free; current max store_uis id is 15).
INSERT OR IGNORE INTO `doodad_func_store_uis` (`id`, `merchant_pack_id`) VALUES
  (16, 282),
  (17, 283),
  (18, 284);

-- Store-UI funcs added to the three cub shop groups, mirroring the shape of existing
-- DoodadFuncStoreUi func rows (next_phase = -1, func_skill_id = 12087, no sound).
INSERT OR IGNORE INTO `doodad_funcs`
  (`id`, `doodad_func_group_id`, `actual_func_id`, `actual_func_type`, `next_phase`,
   `sound_id`, `func_skill_id`, `perm_id`, `act_count`, `popup_warn`, `forbid_on_climb`)
VALUES
  (8000100, 11362, 16, 'DoodadFuncStoreUi', -1, NULL, 12087, 0, 0, 'f', 'f'),
  (8000101, 15304, 17, 'DoodadFuncStoreUi', -1, NULL, 12087, 0, 0, 'f', 'f'),
  (8000102, 15305, 18, 'DoodadFuncStoreUi', -1, NULL, 12087, 0, 0, 'f', 'f');

-- Goods the shop may sell: the three cub items at basic grade.
INSERT OR IGNORE INTO `merchant_goods` (`id`, `merchant_pack_id`, `item_id`, `grade_id`) VALUES
  (8000010, 282, 23590, 0),
  (8000011, 283, 23685, 0),
  (8000012, 284, 23686, 0);

COMMIT;
