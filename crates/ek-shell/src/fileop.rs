//! `ShellBackend`: file operations through the Windows shell.
use ek_core::{volume_key, CancelToken, FileOpBackend, Op, OpKind, StdBackend};
use std::path::Path;

/// Which engine runs an op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Route {
    Std,
    Shell,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn route(op: &Op) -> Route {
    // Shell namespace APIs do not take `\\?\` paths; std::fs does.
    const LONG: usize = 248;
    let long = |p: &Path| p.as_os_str().len() >= LONG;
    let any_long = op.sources.iter().any(|p| long(p)) || op.dest.as_deref().is_some_and(long);
    match &op.kind {
        OpKind::Rename { .. } | OpKind::NewFolder { .. } | OpKind::RemoveEmptyDirs => Route::Std,
        OpKind::Recycle => Route::Shell,
        OpKind::DeletePermanent | OpKind::Copy if any_long => Route::Std,
        OpKind::DeletePermanent | OpKind::Copy => Route::Shell,
        OpKind::Move => match &op.dest {
            None => Route::Std, // StdBackend reports the missing destination
            Some(d) => {
                let vol = volume_key(d);
                if any_long || op.sources.iter().all(|s| volume_key(s) == vol) {
                    Route::Std
                } else {
                    Route::Shell
                }
            }
        },
    }
}

/// Converts IFileOperation's cumulative work units into byte deltas.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct ProgressScaler {
    total_bytes: Option<u64>,
    reported: u64,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl ProgressScaler {
    pub(crate) fn new(total_bytes: Option<u64>) -> Self {
        Self { total_bytes, reported: 0 }
    }
    /// Byte delta for cumulative progress `work_done / work_total`.
    pub(crate) fn update(&mut self, work_total: u64, work_done: u64) -> u64 {
        let Some(total) = self.total_bytes else { return 0 };
        if work_total == 0 {
            return 0;
        }
        let target = (total as u128 * work_done.min(work_total) as u128 / work_total as u128) as u64;
        self.advance_to(target)
    }
    /// Remaining bytes up to the estimate, reported when the op succeeded.
    pub(crate) fn finish(&mut self) -> u64 {
        match self.total_bytes {
            Some(total) => self.advance_to(total),
            None => 0,
        }
    }
    fn advance_to(&mut self, target: u64) -> u64 {
        if target > self.reported {
            let d = target - self.reported;
            self.reported = target;
            d
        } else {
            0
        }
    }
}

/// File operations via the Windows shell (`IFileOperation`), so the Recycle
/// Bin, permissions and long copies behave exactly like in Explorer.
/// Rename, new folder and same-volume moves go to `StdBackend` (plain
/// `MoveFileExW`/`CreateDirectoryW`, instant). Elsewhere: `StdBackend`.
pub struct ShellBackend;

impl FileOpBackend for ShellBackend {
    fn run(&self, op: &Op, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
        #[cfg(windows)]
        {
            if route(op) == Route::Std {
                return StdBackend.run(op, cancel, progress);
            }
            let total = win::take_estimate(op);
            win::run_shell(op, cancel, progress, total)
        }
        #[cfg(not(windows))]
        {
            StdBackend.run(op, cancel, progress)
        }
    }

    /// Copy: bytes of the sources; cross-volume move: the same (it is a
    /// copy + delete). The value is remembered for the `run` that follows on
    /// the same worker thread, so the shell progress can be scaled to bytes.
    fn estimate(&self, op: &Op, cancel: &CancelToken) -> Option<u64> {
        #[cfg(windows)]
        {
            let est = match (&op.kind, route(op)) {
                (OpKind::Copy, _) => StdBackend.estimate(op, cancel),
                (OpKind::Move, Route::Shell) => StdBackend.estimate(&Op { kind: OpKind::Copy, ..op.clone() }, cancel),
                _ => None,
            };
            win::remember_estimate(op, est);
            est
        }
        #[cfg(not(windows))]
        {
            StdBackend.estimate(op, cancel)
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::clipboard::wide_to_path;
    use crate::util::{item_array, wide_shell, win_err};
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Arc, Mutex, MutexGuard};
    use windows::core::{implement, Ref, HRESULT, PCWSTR};
    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
        FOFX_NOMINIMIZEBOX, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_RENAMEONCOLLISION,
        FOF_SILENT, FOF_WANTNUKEWARNING, SIGDN_FILESYSPATH,
    };

    const CANCELLED: &str = "Anulowano";

    thread_local! {
        static LAST_ESTIMATE: RefCell<Option<(Op, u64)>> = const { RefCell::new(None) };
    }

    pub(super) fn remember_estimate(op: &Op, est: Option<u64>) {
        LAST_ESTIMATE.with(|l| *l.borrow_mut() = est.map(|e| (op.clone(), e)));
    }

    pub(super) fn take_estimate(op: &Op) -> Option<u64> {
        LAST_ESTIMATE.with(|l| l.borrow_mut().take().filter(|(o, _)| o == op).map(|(_, e)| e))
    }

    enum Msg {
        Progress(u64, PathBuf),
        /// (source, where it ended up): for undo.
        Moved(PathBuf, PathBuf),
        Done(Result<(), String>),
    }

    /// Runs the op on a fresh STA thread (IFileOperation needs an
    /// apartment-threaded COM thread) and relays its progress here, because
    /// `progress` is not `Send`.
    pub(super) fn run_shell(op: &Op, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path), total: Option<u64>) -> Result<(), String> {
        let (tx, rx) = channel();
        let (op2, cancel2) = (op.clone(), cancel.clone());
        let handle = std::thread::Builder::new()
            .name("ek-fileop".into())
            .spawn(move || {
                let r = sta_perform(&op2, &cancel2, &tx, total);
                let _ = tx.send(Msg::Done(r));
            })
            .map_err(|e| format!("Nie można uruchomić operacji na plikach: {e}"))?;
        let result = loop {
            match rx.recv() {
                Ok(Msg::Progress(d, p)) => progress(d, &p),
                Ok(Msg::Moved(from, to)) => ek_core::jobs::record_result(&from, &to),
                Ok(Msg::Done(r)) => break r,
                Err(_) => break Err("Błąd wewnętrzny operacji na plikach".into()),
            }
        };
        let _ = handle.join();
        result
    }

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn shell_spelling(p: &Path) -> Option<PathBuf> {
        let w = wide_shell(p);
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }.ok()?;
        item_path(&item)
    }

    fn sta_perform(op: &Op, cancel: &CancelToken, tx: &Sender<Msg>, total: Option<u64>) -> Result<(), String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if hr.is_err() {
            return Err(format!("Nie można zainicjować COM: {}", win_err(&hr.into())));
        }
        struct Uninit;
        impl Drop for Uninit {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _uninit = Uninit;
        // Every COM object lives inside `perform` and is released before CoUninitialize.
        perform(op, cancel, tx, total)
    }

    struct SinkState {
        cancel: CancelToken,
        tx: Mutex<Sender<Msg>>,
        scaler: Mutex<ProgressScaler>,
        current: Mutex<PathBuf>,
        first_error: Mutex<Option<String>>,
        failed_verb: &'static str,
        sources: std::collections::HashSet<PathBuf>,
    }

    impl SinkState {
        fn check(&self) -> windows::core::Result<()> {
            // Blocks here while the job is paused: the shell waits for this callback.
            if self.cancel.checkpoint() {
                Err(E_ABORT.into())
            } else {
                Ok(())
            }
        }
        /// Note where a requested item went (not the items inside a folder).
        fn record(&self, item: &Ref<IShellItem>, hr: HRESULT, new: &Ref<IShellItem>) {
            if hr.is_err() {
                return;
            }
            let from = item.as_ref().and_then(item_path).filter(|p| self.sources.contains(p));
            if let (Some(from), Some(to)) = (from, new.as_ref().and_then(item_path)) {
                let _ = lock(&self.tx).send(Msg::Moved(from, to));
            }
        }
        fn send(&self, delta: u64, p: PathBuf) {
            let _ = lock(&self.tx).send(Msg::Progress(delta, p));
        }
        fn starting(&self, item: &Ref<IShellItem>) -> windows::core::Result<()> {
            self.check()?;
            if let Some(p) = item.as_ref().and_then(item_path) {
                *lock(&self.current) = p.clone();
                self.send(0, p);
            }
            Ok(())
        }
        fn finished(&self, item: &Ref<IShellItem>, hr: HRESULT) -> windows::core::Result<()> {
            if hr.is_err() && !self.cancel.is_cancelled() {
                let mut first = lock(&self.first_error);
                if first.is_none() {
                    let what = item.as_ref().and_then(item_path).map(|p| format!(" „{}”", p.display())).unwrap_or_default();
                    *first = Some(format!("{}{what}: {}", self.failed_verb, win_err(&hr.into())));
                }
            }
            self.check()
        }
    }

    fn item_path(item: &IShellItem) -> Option<PathBuf> {
        unsafe {
            let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = wide_to_path(p.as_wide());
            CoTaskMemFree(Some(p.0 as *const _));
            Some(path)
        }
    }

    #[implement(IFileOperationProgressSink)]
    struct Sink(Arc<SinkState>);

    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn StartOperations(&self) -> windows::core::Result<()> {
            self.0.check()
        }
        fn FinishOperations(&self, _hrresult: HRESULT) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _dwflags: u32, psiitem: Ref<IShellItem>, _psznewname: &PCWSTR) -> windows::core::Result<()> {
            self.0.starting(&psiitem)
        }
        fn PostRenameItem(&self, _f: u32, psiitem: Ref<IShellItem>, _n: &PCWSTR, hrrename: HRESULT, _new: Ref<IShellItem>) -> windows::core::Result<()> {
            self.0.finished(&psiitem, hrrename)
        }
        fn PreMoveItem(&self, _f: u32, psiitem: Ref<IShellItem>, _dest: Ref<IShellItem>, _n: &PCWSTR) -> windows::core::Result<()> {
            self.0.starting(&psiitem)
        }
        fn PostMoveItem(&self, _f: u32, psiitem: Ref<IShellItem>, _dest: Ref<IShellItem>, _n: &PCWSTR, hrmove: HRESULT, new: Ref<IShellItem>) -> windows::core::Result<()> {
            self.0.record(&psiitem, hrmove, &new);
            self.0.finished(&psiitem, hrmove)
        }
        fn PreCopyItem(&self, _f: u32, psiitem: Ref<IShellItem>, _dest: Ref<IShellItem>, _n: &PCWSTR) -> windows::core::Result<()> {
            self.0.starting(&psiitem)
        }
        fn PostCopyItem(&self, _f: u32, psiitem: Ref<IShellItem>, _dest: Ref<IShellItem>, _n: &PCWSTR, hrcopy: HRESULT, new: Ref<IShellItem>) -> windows::core::Result<()> {
            self.0.record(&psiitem, hrcopy, &new);
            self.0.finished(&psiitem, hrcopy)
        }
        fn PreDeleteItem(&self, _f: u32, psiitem: Ref<IShellItem>) -> windows::core::Result<()> {
            self.0.starting(&psiitem)
        }
        fn PostDeleteItem(&self, _f: u32, psiitem: Ref<IShellItem>, hrdelete: HRESULT, new: Ref<IShellItem>) -> windows::core::Result<()> {
            self.0.record(&psiitem, hrdelete, &new);
            self.0.finished(&psiitem, hrdelete)
        }
        fn PreNewItem(&self, _f: u32, _dest: Ref<IShellItem>, _n: &PCWSTR) -> windows::core::Result<()> {
            self.0.check()
        }
        fn PostNewItem(&self, _f: u32, _dest: Ref<IShellItem>, _n: &PCWSTR, _t: &PCWSTR, _a: u32, _hr: HRESULT, _new: Ref<IShellItem>) -> windows::core::Result<()> {
            self.0.check()
        }
        fn UpdateProgress(&self, iworktotal: u32, iworksofar: u32) -> windows::core::Result<()> {
            self.0.check()?;
            let d = lock(&self.0.scaler).update(iworktotal as u64, iworksofar as u64);
            if d > 0 {
                let cur = lock(&self.0.current).clone();
                self.0.send(d, cur);
            }
            Ok(())
        }
        fn ResetTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
    }

    fn perform(op: &Op, cancel: &CancelToken, tx: &Sender<Msg>, total: Option<u64>) -> Result<(), String> {
        let failed_verb = match op.kind {
            OpKind::Copy => "Nie można skopiować",
            OpKind::Move => "Nie można przenieść",
            OpKind::Recycle => "Nie można przenieść do Kosza",
            OpKind::DeletePermanent => "Nie można usunąć",
            _ => return Err("Błąd wewnętrzny: nieobsługiwana operacja powłoki".into()),
        };
        let fo: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }
            .map_err(|e| format!("Nie można uruchomić mechanizmu operacji Windows: {}", win_err(&e)))?;
        // The app asks for confirmation itself; Windows UI stays hidden.
        let mut flags = FOF_NOCONFIRMATION | FOF_NOCONFIRMMKDIR | FOF_SILENT | FOF_NOERRORUI | FOFX_NOMINIMIZEBOX;
        match op.kind {
            // WANTNUKEWARNING: if an item cannot go to the Recycle Bin (too big,
            // network drive), Windows asks instead of deleting it permanently.
            OpKind::Recycle => flags |= FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING,
            // v1 policy: name collisions are auto-renamed, never overwritten.
            OpKind::Copy | OpKind::Move => flags |= FOF_RENAMEONCOLLISION | FOF_ALLOWUNDO,
            _ => {}
        }
        unsafe { fo.SetOperationFlags(flags) }.map_err(|e| format!("{failed_verb}: {}", win_err(&e)))?;

        let state = Arc::new(SinkState {
            cancel: cancel.clone(),
            tx: Mutex::new(tx.clone()),
            scaler: Mutex::new(ProgressScaler::new(total)),
            current: Mutex::new(op.sources.first().cloned().unwrap_or_default()),
            first_error: Mutex::new(None),
            failed_verb,
            // As the shell spells them: typed case and short (8.3) names differ.
            sources: op.sources.iter().flat_map(|p| [Some(p.clone()), shell_spelling(p)]).flatten().collect(),
        });
        let sink: IFileOperationProgressSink = Sink(state.clone()).into();
        let cookie = unsafe { fo.Advise(&sink) }.map_err(|e| format!("{failed_verb}: {}", win_err(&e)))?;

        let queued = (|| -> Result<(), String> {
            let items = item_array(&op.sources)?;
            let r = match op.kind {
                OpKind::Copy | OpKind::Move => {
                    let dest = op.dest.as_deref().ok_or("Brak folderu docelowego")?;
                    let dw = wide_shell(dest);
                    let di: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(dw.as_ptr()), None) }
                        .map_err(|e| format!("Nie znaleziono folderu docelowego „{}”: {}", dest.display(), win_err(&e)))?;
                    if op.kind == OpKind::Copy {
                        unsafe { fo.CopyItems(&items, &di) }
                    } else {
                        unsafe { fo.MoveItems(&items, &di) }
                    }
                }
                _ => unsafe { fo.DeleteItems(&items) },
            };
            r.map_err(|e| format!("{failed_verb}: {}", win_err(&e)))
        })();
        let performed = match queued {
            Ok(()) => unsafe { fo.PerformOperations() }.map_err(|e| format!("{failed_verb}: {}", win_err(&e))),
            Err(e) => Err(e),
        };
        let aborted = unsafe { fo.GetAnyOperationsAborted() }.map(|b| b.as_bool()).unwrap_or(false);
        let _ = unsafe { fo.Unadvise(cookie) };

        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        let first = lock(&state.first_error).take();
        performed.map_err(|e| first.clone().unwrap_or(e))?;
        if let Some(e) = first {
            return Err(e);
        }
        if aborted {
            return Err(format!("{failed_verb}: operacja została przerwana"));
        }
        let rest = lock(&state.scaler).finish();
        if rest > 0 {
            state.send(rest, lock(&state.current).clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn op(kind: OpKind, src: &[&str], dest: Option<&str>) -> Op {
        Op { kind, sources: src.iter().map(PathBuf::from).collect(), dest: dest.map(PathBuf::from) }
    }

    #[test]
    fn route_rules() {
        assert_eq!(route(&op(OpKind::Rename { new_name: "b".into() }, &[r"C:\a"], None)), Route::Std);
        assert_eq!(route(&op(OpKind::NewFolder { name: "n".into() }, &[], Some(r"C:\a"))), Route::Std);
        assert_eq!(route(&op(OpKind::Recycle, &[r"C:\a", r"C:\b"], None)), Route::Shell);
        assert_eq!(route(&op(OpKind::DeletePermanent, &[r"C:\a"], None)), Route::Shell);
        assert_eq!(route(&op(OpKind::Copy, &[r"C:\a"], Some(r"C:\d"))), Route::Shell);
        assert_eq!(route(&op(OpKind::Move, &[r"C:\a", r"c:\b"], Some(r"C:\d"))), Route::Std, "same volume → rename");
        assert_eq!(route(&op(OpKind::Move, &[r"C:\a", r"D:\b"], Some(r"C:\d"))), Route::Shell);
        assert_eq!(route(&op(OpKind::Move, &[r"\\srv\s\a"], Some(r"\\SRV\s\d"))), Route::Std);
    }

    #[test]
    fn route_long_paths_avoid_the_shell_except_recycle() {
        let long = format!(r"C:\{}", "x".repeat(300));
        let l = long.as_str();
        assert_eq!(route(&op(OpKind::Copy, &[l], Some(r"D:\d"))), Route::Std);
        assert_eq!(route(&op(OpKind::Move, &[l], Some(r"D:\d"))), Route::Std);
        assert_eq!(route(&op(OpKind::DeletePermanent, &[l], None)), Route::Std);
        assert_eq!(route(&op(OpKind::Copy, &[r"C:\a"], Some(l))), Route::Std);
        assert_eq!(route(&op(OpKind::Recycle, &[l], None)), Route::Shell, "only the shell can recycle");
    }

    #[test]
    fn scaler_turns_cumulative_units_into_byte_deltas() {
        let mut s = ProgressScaler::new(Some(1000));
        let mut sum = 0;
        for done in [0, 10, 25, 25, 50, 100] {
            sum += s.update(100, done);
        }
        assert_eq!(sum, 1000);
        assert_eq!(s.finish(), 0);
    }

    #[test]
    fn scaler_never_goes_backwards_and_tops_up_on_finish() {
        let mut s = ProgressScaler::new(Some(1000));
        assert_eq!(s.update(100, 50), 500);
        assert_eq!(s.update(200, 50), 0, "total grew: fraction dropped, no negative delta");
        assert_eq!(s.update(100, 150), 500, "done beyond total is clamped");
        let mut s = ProgressScaler::new(Some(1000));
        assert_eq!(s.update(0, 0), 0);
        assert_eq!(s.update(100, 30), 300);
        assert_eq!(s.finish(), 700);
        assert_eq!(s.finish(), 0);
    }

    #[test]
    fn scaler_without_total_reports_nothing() {
        let mut s = ProgressScaler::new(None);
        assert_eq!(s.update(100, 50), 0);
        assert_eq!(s.finish(), 0);
    }

    #[test]
    fn backend_runs_std_ops_everywhere() {
        let d = tempfile::tempdir().unwrap();
        let o = Op { kind: OpKind::NewFolder { name: "Nowy folder".into() }, sources: vec![], dest: Some(d.path().to_path_buf()) };
        ShellBackend.run(&o, &CancelToken::new(), &mut |_, _| {}).unwrap();
        assert!(d.path().join("Nowy folder").is_dir());
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "uses the real shell (IFileOperation, Recycle Bin)"]
    fn smoke_shell_copy_move_recycle() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.bin");
        std::fs::write(&src, vec![7u8; 3 << 20]).unwrap();
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let copy = Op { kind: OpKind::Copy, sources: vec![src.clone()], dest: Some(out.clone()) };
        let est = ShellBackend.estimate(&copy, &CancelToken::new());
        assert_eq!(est, Some(3 << 20));
        let mut sum = 0;
        ShellBackend.run(&copy, &CancelToken::new(), &mut |d, _| sum += d).unwrap();
        assert_eq!(sum, 3 << 20, "deltas add up to the estimate");
        assert!(out.join("a.bin").exists());
        // second copy auto-renames instead of overwriting
        ShellBackend.run(&copy, &CancelToken::new(), &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);
        let recycle = Op { kind: OpKind::Recycle, sources: vec![out.join("a.bin")], dest: None };
        ShellBackend.run(&recycle, &CancelToken::new(), &mut |_, _| {}).unwrap();
        assert!(!out.join("a.bin").exists());
        let del = Op { kind: OpKind::DeletePermanent, sources: vec![src.clone()], dest: None };
        ShellBackend.run(&del, &CancelToken::new(), &mut |_, _| {}).unwrap();
        assert!(!src.exists());
        let cancelled = CancelToken::new();
        cancelled.cancel();
        assert!(ShellBackend.run(&copy, &cancelled, &mut |_, _| {}).is_err());
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "uses the real shell (IFileOperation, Recycle Bin)"]
    fn smoke_undo_through_the_recycle_bin() {
        use ek_core::undo::{run, steps_for};
        let d = tempfile::tempdir().unwrap();
        // The folder is spelled differently from the disk, as typed paths and short names are.
        let typed = PathBuf::from(d.path().to_string_lossy().to_uppercase());
        let file = typed.join("zażółć.txt");
        let folder = typed.join("folder");
        std::fs::write(&file, "treść").unwrap();
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("w środku.txt"), "x").unwrap();
        let go = |op: Op| {
            ek_core::jobs::take_results();
            ShellBackend.run(&op, &CancelToken::new(), &mut |_, _| {}).unwrap();
            steps_for(&op.kind, &ek_core::jobs::take_results())
        };
        let mut no_recycle = |_| -> Result<(), String> { panic!("nothing to recycle") };

        let deleted = go(Op { kind: OpKind::Recycle, sources: vec![file.clone(), folder.clone()], dest: None });
        assert_eq!(deleted.len(), 2, "{deleted:?}");
        assert!(!file.exists() && !folder.exists());
        let (moved, errors) = run(&deleted, &mut no_recycle);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(moved.len(), 2);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "treść");
        assert!(folder.join("w środku.txt").exists());

        // Copy next to a taken name: undo removes only the new copy.
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("zażółć.txt"), "stare").unwrap();
        let copied = go(Op { kind: OpKind::Copy, sources: vec![file.clone()], dest: Some(out.clone()) });
        assert_eq!(copied.len(), 1, "{copied:?}");
        let (_, errors) = run(&copied, &mut |paths| {
            ShellBackend.run(&Op { kind: OpKind::Recycle, sources: paths, dest: None }, &CancelToken::new(), &mut |_, _| {})
        });
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
        assert_eq!(std::fs::read_to_string(out.join("zażółć.txt")).unwrap(), "stare");
    }
    #[test]
    #[cfg(not(windows))]
    fn non_windows_delegates_copy_to_std() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.txt");
        std::fs::write(&src, b"hello").unwrap();
        let dest = d.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        let o = Op { kind: OpKind::Copy, sources: vec![src], dest: Some(dest.clone()) };
        assert_eq!(ShellBackend.estimate(&o, &CancelToken::new()), Some(5));
        let mut sum = 0;
        ShellBackend.run(&o, &CancelToken::new(), &mut |d, _| sum += d).unwrap();
        assert_eq!(sum, 5);
        assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"hello");
    }
}
