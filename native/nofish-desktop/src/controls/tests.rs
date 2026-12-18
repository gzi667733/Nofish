use super::*;
pub(crate) fn check_idle_worker(d: &mut Desk) {
    let (send, requests) = mpsc::channel();
    let (_tx, receive) = mpsc::channel();
    d.controls = Controls {
        worker: Some(Worker { send, receive }),
        ..Default::default()
    };
    d.controls_select(Center);
    assert!(requests.try_recv().is_ok());
    d.controls_select(Closed);
    d.controls_select(Center);
    assert!(matches!(
        requests.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    d.controls_select(Closed);
    d.controls.idle = Some(std::time::Instant::now() - std::time::Duration::from_secs(6));
    d.release_idle_controls();
    assert!(d.controls.worker.is_none());
}
#[test]
fn slider_ends_and_drag_outside() {
    let b = slider_hit(r(77, 181, 208, 38));
    for (x, n) in [(0, 0), (69, 0), (77, 0), (181, 50), (285, 100), (300, 100)] {
        assert_eq!(slider_value(b, x), n);
    }
}
#[test]
fn controls_paging_and_cancel() {
    let mut state = Controls {
        tab: Wifi,
        password: "test".into(),
        edit: Some(WifiRow::default()),
        ..Default::default()
    };
    state.snap.networks.resize(6, WifiRow::default());
    assert_eq!(state.len().div_ceil(state.page_size()), 2);
    state.reset_input();
    assert!(state.password.is_empty() && state.edit.is_none());
    state.tab = Mixer;
    state.snap.sessions.resize(5, Session::default());
    assert_eq!(state.len().div_ceil(state.page_size()), 2);
}
#[test]
#[ignore = "Read-only integration test for the installed Windows devices"]
fn live_controls() {
    use std::time::{Duration, Instant};
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _graphics = UiRuntime::start().expect("GDI+ initialization");
        {
            let mut d = Desk::new(
                Data::load(PathBuf::from(std::env::var_os("NF_PROBE_DATA").unwrap())).unwrap(),
                true,
            );
            d.main = window("NofishTestControlsBar").unwrap();
            d.pop = window("NofishTestControlsPopup").unwrap();
            d.redraw_bar();
            d.select(Center);
            for tab in [Home, Outputs, Mixer, Bluetooth, Wifi] {
                let start = Instant::now();
                if tab != Home {
                    d.click(Control(Open(tab)), 0)
                } else {
                    d.redraw();
                }
                let first = start.elapsed().as_millis();
                while d.controls.busy {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        if msg.message == CONTROL_READY {
                            d.event(&msg);
                        } else {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                    assert!(start.elapsed() < Duration::from_secs(30));
                    std::thread::sleep(Duration::from_millis(5));
                }
                println!(
                    "{tab:?} first={first} ms complete={} ms rows={} error={}",
                    start.elapsed().as_millis(),
                    d.controls.len(),
                    d.controls.notice
                );
                assert_eq!(tab, d.controls.tab);
                assert!(d.controls.notice.is_empty());
                if tab == Home {
                    for a in [
                        Toggle(0),
                        Toggle(1),
                        Open(Wifi),
                        Open(Bluetooth),
                        Open(Mixer),
                        Open(Outputs),
                    ] {
                        assert!(d.hits.iter().any(|(_, act)| *act == Control(a)));
                    }
                }
                if tab == Wifi {
                    if d.controls.len() > 5 {
                        d.click(Next, 0);
                        assert_eq!(d.index, 1);
                        d.click(Prev, 0);
                    }
                    if let Some(i) = d
                        .controls
                        .snap
                        .networks
                        .iter()
                        .position(|n| n.secure && !n.connected)
                    {
                        d.click(Control(Pick(i)), 0);
                        d.control_input(65);
                        assert_eq!(d.controls.password, "A");
                        d.control_back();
                        assert!(d.controls.password.is_empty());
                    }
                }
            }
            d.select(Closed);
            assert!(d.controls.worker.is_none());
            DestroyWindow(d.pop);
            DestroyWindow(d.main);
        }
    }
}
