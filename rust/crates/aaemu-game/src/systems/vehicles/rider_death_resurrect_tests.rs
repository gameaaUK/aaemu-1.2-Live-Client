//! A character that dies on its mount and takes the in-place resurrection ("Respawn: Blessings",
//! `ui_texts` 1324 `grace_revive`; the 1.2 client sends `CSResurrectCharacterPacket(in_place =
//! true)`) must come back where it died, not at the world origin.

use super::*;

/// Mounts `pa` on its freshly summoned mate and returns the mate.
fn mount(server: &GameServer, pa: &PlayerRef, item_id: u64) -> MateRef {
    mates::spawn_mount(server, pa, item_id);
    let mate = server
        .systems
        .vehicles
        .mates
        .get(0)
        .get_active_mates(1)
        .pop()
        .expect("active mate");
    let tl = u32::from(mate.data().unit.tl_id);
    mates::mount_mate(server, pa, tl, attach_point::DRIVER, 1);
    assert!(pa.data().is_riding);
    mate
}

/// The (x, y, z) of the `SCCharacterResurrectedPacket` in `frames`.
fn resurrected_at(frames: &[(u16, Vec<u8>)]) -> (f32, f32, f32) {
    let mut s = PacketStream::from_bytes(body(frames, sc::SCCharacterResurrectedPacket));
    s.read_bc().expect("unit id");
    s.read_position().expect("position")
}

#[tokio::test]
async fn a_rider_killed_on_its_mount_resurrects_in_place_where_it_died() {
    let server = server_with(data());
    let mut a = TestClient::new(&server, 1, 1);
    let (pa, item_id) = player_with_item(&server, &a, 1, PA, (100.0, 100.0), MATE_ITEM);
    a.conn.active_char = Some(pa.clone());
    let mate = mount(&server, &pa, item_id);
    // The mount ran off (client-driven `VehicleMove`): the rider is the mate's child at local
    // (0, 0, 0), so only the mate's position says where the rider is.
    mate.data().unit.transform.set_xyz(140.0, 120.0, 100.0);
    assert_eq!(pa.data().unit.transform.parent_obj_id, mate.obj_id);
    a.drain();

    // Killed on the mount (any killer: the mate goes with its dead owner, `DespawnMate`).
    pa.data().unit.hp = 0;
    let victim = WorldObject::from(&pa);
    crate::systems::skills::combat::do_die(
        &server,
        &victim,
        Some(&victim),
        crate::systems::skills::types::KillReason::Damage,
    );
    assert!(server.world.world(0).unwrap().mate(mate.obj_id).is_none());
    let t = pa.data().unit.transform;
    assert_eq!(t.parent_obj_id, 0, "the dead rider left the despawned mate");
    let w = server.world.world(0).unwrap().world_pos_rot(&victim);
    assert!(
        (w.x - 140.0).abs() < 0.01 && (w.y - 120.0).abs() < 0.01,
        "the corpse lies where the mount was, not at ({}, {}, {})",
        w.x,
        w.y,
        w.z
    );
    a.drain();

    // "Respawn: Blessings": the free in-place offer, then CSResurrectCharacter(in_place = true).
    crate::systems::skills::resurrect::offer_resurrection(&pa);
    crate::systems::skills::resurrect::resurrect_character(&server, &pa, true);
    let (x, y, _) = resurrected_at(&a.drain());
    assert!(
        (x - 140.0).abs() < 0.1 && (y - 120.0).abs() < 0.1,
        "SCCharacterResurrected at ({x}, {y}), expected the death spot (140, 120)"
    );
    let t = pa.data().unit.transform;
    assert!(
        (t.x - 140.0).abs() < 0.01 && (t.y - 120.0).abs() < 0.01,
        "server copy at ({}, {}, {})",
        t.x,
        t.y,
        t.z
    );
}

/// The live 1.2 report (2026-11-29, a server built before the despawn unmounted by mate
/// reference): the dead rider's mount was deleted while the rider still sat in it, and the
/// server held the character at (0, 0, 0). `World::delete` (`Transform.DetachAll()`) must leave
/// a child that is still attached at its world position, in the grid, so the in-place
/// resurrection answers the death spot.
#[tokio::test]
async fn deleting_a_mount_with_its_rider_still_seated_keeps_the_rider_where_it_is() {
    let server = server_with(data());
    let mut a = TestClient::new(&server, 1, 1);
    let (pa, item_id) = player_with_item(&server, &a, 1, PA, (100.0, 100.0), MATE_ITEM);
    a.conn.active_char = Some(pa.clone());
    let mate = mount(&server, &pa, item_id);
    mate.data().unit.transform.set_xyz(140.0, 120.0, 100.0);
    let region = pa.region();
    assert!(region.is_some());
    a.drain();

    // No unmount: the mount leaves the world with the rider still its child.
    let world = server.world.world(0).unwrap();
    world.delete(&mate);
    assert!(world.mate(mate.obj_id).is_none());
    let t = pa.data().unit.transform;
    assert_eq!(t.parent_obj_id, 0);
    assert_eq!((t.x, t.y, t.z), (140.0, 120.0, 100.0));
    assert_eq!(pa.region(), region, "the rider stays in the grid");

    pa.data().unit.hp = 0;
    crate::systems::skills::resurrect::offer_resurrection(&pa);
    crate::systems::skills::resurrect::resurrect_character(&server, &pa, true);
    let (x, y, _) = resurrected_at(&a.drain());
    assert!(
        (x - 140.0).abs() < 0.1 && (y - 120.0).abs() < 0.1,
        "SCCharacterResurrected at ({x}, {y}), expected (140, 120)"
    );
}
