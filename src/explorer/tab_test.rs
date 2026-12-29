use super::*;

pub(crate) fn prepare(tem: &mut Tem, path: PathBuf, window: &mut Window, cx: &mut Context<Tem>) {
    tem.local_files.path = Some(Location::Local(path));
    tem.toggle_files(window, cx);
}

pub(crate) fn ready(tem: &Tem) -> bool {
    let files = &tem.remote.as_ref().unwrap().files;
    files.pending.is_none()
        && files.error.is_none()
        && files.path == Some(Location::Remote("/".into()))
        && tem.local_files.entries.len() == 1
}

pub(crate) fn upload(tem: &mut Tem, window: &mut Window, cx: &mut Context<Tem>) {
    tem.local_files.select(0, false, false);
    assert!(tem.can_transfer(Side::Local));
    tem.start_transfer(Side::Local, window, cx);
}

pub(crate) fn paused(tem: &Tem) -> bool {
    tem.remote
        .as_ref()
        .unwrap()
        .transfers
        .has_partial_progress()
}

pub(crate) fn completed(tem: &Tem) -> bool {
    let remote = tem.remote.as_ref().unwrap();
    remote.transfers.all_succeeded()
        && remote
            .files
            .entries
            .iter()
            .any(|e| e.name == "tab.bin" && e.size == Some(80_000))
}

pub(crate) fn idle(tem: &Tem) -> bool {
    let queue = &tem.remote.as_ref().unwrap().transfers;
    !queue.is_running() && queue.height(gpui::px(400.)) == gpui::px(0.)
}
