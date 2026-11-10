-- Marketplace (ICS cash shop) listing: Expansion Scroll (item 8000025, "Expands the
-- number of available slots in bags and warehouses") sold for 1000 credits.
-- The ICS tables were empty; this creates the first listing. Shop id 2000200 is free.
-- Idempotent via REPLACE. Server loads the shop at startup (restart required).
START TRANSACTION;
REPLACE INTO `ics_shop_items` (`shop_id`, `display_item_id`, `name`, `shop_buttons`, `remaining`)
VALUES (2000200, 8000025, 'Expansion Scroll', 0, -1);
REPLACE INTO `ics_skus` (`sku`, `shop_id`, `position`, `item_id`, `item_count`, `is_default`, `currency`, `price`)
VALUES (2000200, 2000200, 1, 8000025, 1, 1, 0, 1000);
REPLACE INTO `ics_menu` (`id`, `main_tab`, `sub_tab`, `tab_pos`, `shop_id`)
VALUES (2000200, 1, 1, 1, 2000200);
COMMIT;
