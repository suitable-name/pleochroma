//! A lock that another holder gives up soon is waited for.

use super::*;

#[test]
fn a_briefly_held_lock_is_waited_for_on_resume() {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    drop(lease);
    let marker = path.join(FRAME_MARKER_FILE);
    let (locked, ready) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&marker)
            .unwrap();
        file.lock().unwrap();
        locked.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        drop(file);
    });
    ready.recv().unwrap();
    let resumed = VideoFolder::acquire(&path, "owner").unwrap();
    assert_eq!(resumed.owner.token, "owner");
    drop(resumed);
    holder.join().unwrap();
    fs::remove_dir_all(path).unwrap();
}
