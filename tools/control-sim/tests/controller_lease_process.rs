//! 真实 Windows 对象/进程，名称和文件逐次隔离；不运行应用或访问硬件。
#[path = "support/lease.rs"]
mod support;
use support::Fixture;

#[test]
fn concurrent_main_processes_have_exactly_one_controller() {
    let mut f = Fixture::new();
    f.spawn("a", "owner");
    f.spawn("b", "owner");
    let a = f.wait("a.result");
    let b = f.wait("b.result");
    assert!(matches!(
        (a.as_str(), b.as_str()),
        ("ACQUIRED", "BUSY") | ("BUSY", "ACQUIRED")
    ));
    f.signal("release-parent");
    f.finish("a", true);
    f.finish("b", true);
}

#[test]
fn normal_exit_releases_control_for_a_later_main_process() {
    let mut f = Fixture::new();
    f.spawn("owner", "owner");
    assert_eq!(f.wait("owner.result"), "ACQUIRED");
    f.spawn("duplicate", "probe");
    assert_eq!(f.wait("duplicate.result"), "BUSY");
    f.finish("duplicate", true);
    f.signal("release-parent");
    f.finish("owner", true);
    f.spawn("next", "probe");
    assert_eq!(f.wait("next.result"), "ACQUIRED");
    f.finish("next", true);
}

#[test]
fn killed_main_without_workers_leaves_no_stale_lock() {
    let mut f = Fixture::new();
    f.spawn("owner", "owner");
    assert_eq!(f.wait("owner.result"), "ACQUIRED");
    f.kill("owner");
    f.spawn("next", "probe");
    assert_eq!(f.wait("next.result"), "ACQUIRED");
    f.finish("next", true);
}

#[test]
fn retained_worker_keeps_control_after_parent_is_killed() {
    let mut f = Fixture::new();
    f.spawn("parent", "owner");
    assert_eq!(f.wait("parent.result"), "ACQUIRED");
    f.spawn("worker", "worker");
    assert_eq!(f.wait("worker.result"), "RETAINED");
    f.kill("parent");
    f.spawn("too-early", "probe");
    assert_eq!(f.wait("too-early.result"), "BUSY");
    f.finish("too-early", true);
    f.signal("release-worker");
    f.finish("worker", true);
    f.spawn("next", "probe");
    assert_eq!(f.wait("next.result"), "ACQUIRED");
    f.finish("next", true);
}

#[test]
fn worker_death_does_not_release_a_living_main_process() {
    let mut f = Fixture::new();
    f.spawn("parent", "owner");
    assert_eq!(f.wait("parent.result"), "ACQUIRED");
    f.spawn("worker", "worker");
    assert_eq!(f.wait("worker.result"), "RETAINED");
    f.kill("worker");
    f.spawn("duplicate", "probe");
    assert_eq!(f.wait("duplicate.result"), "BUSY");
    f.finish("duplicate", true);
    f.signal("release-parent");
    f.finish("parent", true);
    f.spawn("next", "probe");
    assert_eq!(f.wait("next.result"), "ACQUIRED");
    f.finish("next", true);
}

#[test]
fn worker_cannot_initialize_without_main_control() {
    let mut f = Fixture::new();
    f.spawn("orphan", "worker");
    assert!(f.wait("orphan.result").contains("主控制权不存在"));
    f.finish("orphan", false);
    f.spawn("next", "probe");
    assert_eq!(f.wait("next.result"), "ACQUIRED");
    f.finish("next", true);
}
