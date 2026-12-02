-- Backfill the 22 missing loot packs (9734-9755) for the 1.2 Unidentified Greatclubs
-- (items 35823-35844, gain_loot_pack_item_effects 8000015-8000036).
--
-- In 1.2 compact.sqlite3, items 35823-35844 all have valid use_skill_id -> skill_effects ->
-- GainLootPackItemEffect rows pointing to loot_pack_id 9734-9755, and all 22 target Greatclubs
-- (items 35845-35865, 35870) and item_grade_distributions (15, 16, 17, 22, 23, 24, 25) already
-- exist in 1.2 compact.sqlite3. However, loots and loot_groups contain zero rows for packs
-- 9734-9755, so identifying any of these 22 quest Greatclubs yields nothing.
--
-- Source: verified 1-to-1 against 10.x zone game_decrypted.sqlite3 (ArcheAge Returns r575)
-- loots (ids 81735-81756) and loot_groups (grade distributions 15-17, 22-25, identical rows in
-- 1.2 item_grade_distributions).
--
-- Idempotent: every INSERT checks NOT EXISTS on (loot_pack_id, item_id) / (pack_id, group_no),
-- so applying the patch multiple times changes nothing.

BEGIN;

-- loots (1.2 ids max at 80216 below the 8000001+ patch range; 81735-81756 are the XLGames ids)
INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81735, 1, 35845, 10000000, 1, 1, 9734, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9734 AND `item_id` = 35845);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81736, 1, 35846, 10000000, 1, 1, 9735, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9735 AND `item_id` = 35846);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81737, 1, 35847, 10000000, 1, 1, 9736, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9736 AND `item_id` = 35847);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81738, 1, 35848, 10000000, 1, 1, 9737, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9737 AND `item_id` = 35848);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81739, 1, 35849, 10000000, 1, 1, 9738, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9738 AND `item_id` = 35849);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81740, 1, 35850, 10000000, 1, 1, 9739, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9739 AND `item_id` = 35850);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81741, 1, 35851, 10000000, 1, 1, 9740, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9740 AND `item_id` = 35851);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81742, 1, 35852, 10000000, 1, 1, 9741, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9741 AND `item_id` = 35852);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81743, 1, 35853, 10000000, 1, 1, 9742, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9742 AND `item_id` = 35853);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81744, 1, 35854, 10000000, 1, 1, 9743, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9743 AND `item_id` = 35854);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81745, 1, 35855, 10000000, 1, 1, 9744, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9744 AND `item_id` = 35855);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81746, 1, 35856, 10000000, 1, 1, 9745, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9745 AND `item_id` = 35856);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81747, 1, 35857, 10000000, 1, 1, 9746, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9746 AND `item_id` = 35857);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81748, 1, 35858, 1000000, 1, 1, 9747, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9747 AND `item_id` = 35858);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81749, 1, 35859, 10000000, 1, 1, 9748, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9748 AND `item_id` = 35859);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81750, 1, 35860, 10000000, 1, 1, 9749, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9749 AND `item_id` = 35860);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81751, 1, 35861, 10000000, 1, 1, 9750, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9750 AND `item_id` = 35861);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81752, 1, 35862, 10000000, 1, 1, 9751, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9751 AND `item_id` = 35862);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81753, 1, 35863, 1000000, 1, 1, 9752, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9752 AND `item_id` = 35863);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81754, 1, 35864, 10000000, 1, 1, 9753, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9753 AND `item_id` = 35864);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81755, 1, 35865, 10000000, 1, 1, 9754, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9754 AND `item_id` = 35865);

INSERT INTO `loots` (`id`, `group`, `item_id`, `drop_rate`, `min_amount`, `max_amount`, `loot_pack_id`, `grade_id`, `always_drop`)
SELECT 81756, 1, 35870, 10000000, 1, 1, 9755, 0, 'f'
WHERE NOT EXISTS (SELECT 1 FROM `loots` WHERE `loot_pack_id` = 9755 AND `item_id` = 35870);

-- loot_groups (1.2 patch range starts at 8000001..8000023; use 8000101..8000122)
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000101, 9734, 1, 10000000, 15 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9734 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000102, 9735, 1, 10000000, 15 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9735 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000103, 9736, 1, 10000000, 15 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9736 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000104, 9737, 1, 10000000, 15 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9737 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000105, 9738, 1, 10000000, 15 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9738 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000106, 9739, 1, 10000000, 15 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9739 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000107, 9740, 1, 10000000, 15 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9740 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000108, 9741, 1, 10000000, 15 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9741 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000109, 9742, 1, 10000000, 16 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9742 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000110, 9743, 1, 10000000, 16 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9743 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000111, 9744, 1, 10000000, 17 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9744 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000112, 9745, 1, 10000000, 17 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9745 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000113, 9746, 1, 10000000, 22 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9746 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000114, 9747, 1, 10000000, 22 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9747 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000115, 9748, 1, 10000000, 22 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9748 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000116, 9749, 1, 10000000, 22 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9749 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000117, 9750, 1, 10000000, 22 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9750 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000118, 9751, 1, 10000000, 22 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9751 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000119, 9752, 1, 10000000, 23 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9752 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000120, 9753, 1, 10000000, 24 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9753 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000121, 9754, 1, 10000000, 24 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9754 AND `group_no` = 1);
INSERT INTO `loot_groups` (`id`, `pack_id`, `group_no`, `drop_rate`, `item_grade_distribution_id`)
SELECT 8000122, 9755, 1, 10000000, 25 WHERE NOT EXISTS (SELECT 1 FROM `loot_groups` WHERE `pack_id` = 9755 AND `group_no` = 1);

COMMIT;
