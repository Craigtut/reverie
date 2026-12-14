//! Use the same command names, channel representation and camelCase fields
//! as the WebView client. Intercept only the final handoff to JavaScript.
use super::*;

fn frame(desktop: &Desktop, index: usize) -> Vec<u8> {
    let (callback, position, bytes) = desktop
        .frames
        .recv_timeout(Duration::from_secs(5))
        .expect("no terminal frame");
    assert_eq!((callback, position), (42, index));
    bytes
}

#[test]
fn i6_i10_i11_terminal_channel_tracks_resize_history_and_live_removal() {
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    let viewer = Desktop::new(&runtime, "Studio");
    let host = Desktop::new(&runtime, "Laptop");
    let screen = screen::Screen::install(&host.delivery);
    let id = pair(&viewer, &host);
    let state = viewer.observe(|peer| peer["workspace"]["control"]["runs"][0].is_object());
    let workspace = &state["devices"][0]["workspace"];
    let control = &workspace["control"];
    assert_eq!(control["runs"][0], json!(screen.run));
    let target = json!({
        "owner":workspace["machineId"], "connection":control["connection"],
        "viewerEpoch":state["viewerEpoch"], "pairing":id, "run":control["runs"][0],
        "attachment":Uuid::new_v4()
    });
    let open = json!({"target":target,"cols":80,"rows":24,"frames":"__CHANNEL__:42"});
    let action = |sequence: u32, action: Value| {
        command(
            &viewer.main,
            "device_link_terminal_action",
            json!({"target":target,"sequence":sequence,"action":action}),
        )
    };
    let history = |generation: u32| {
        call(
            &viewer.main,
            "device_link_terminal_history",
            json!({"target":target,"generation":generation,"start":9,"count":1}),
        )
    };
    command(&viewer.main, "device_link_terminal_open", open.clone()).unwrap();
    let seed = frame(&viewer, 0);
    assert_eq!(&seed[..7], &[1, 1, 0, 0, 0, 2, 80]);
    assert!(history(1).is_err());
    action(0, json!({"kind":"received","generation":1})).unwrap();
    action(1, json!({"kind":"input","generation":1,"text":"a"})).unwrap();
    assert_eq!(frame(&viewer, 1)[5], 1);
    let InvokeResponseBody::Raw(band) = history(1).unwrap() else {
        panic!("expected binary history")
    };
    assert_eq!(&band[..6], &[2, 1, 0, 0, 0, 9]);
    action(2, json!({"kind":"received","generation":1})).unwrap();
    action(
        3,
        json!({"kind":"resize","generation":1,"cols":90,"rows":24}),
    )
    .unwrap();
    assert_eq!(&frame(&viewer, 2)[..7], &[1, 2, 0, 0, 0, 2, 90]);
    action(4, json!({"kind":"received","generation":2})).unwrap();
    assert!(history(1).is_err());
    assert!(matches!(history(2), Ok(InvokeResponseBody::Raw(_))));
    action(5, json!({"kind":"paste","generation":2,"text":"bc"})).unwrap();
    assert_eq!(frame(&viewer, 3)[5], 1);
    assert_eq!(screen.text(), "abc");
    // The last frame is still awaiting display when the user removes the host.
    let removed = viewer.send(json!({"action":"remove","pairing":id}));
    assert_eq!(removed["cleanupComplete"], true);
    assert!(frame(&viewer, 4).is_empty());
    runtime.block_on(screen.wait_released());
    assert!(action(6, json!({"kind":"renew"})).is_err());
    assert!(history(2).is_err());
    assert!(command(&viewer.main, "device_link_terminal_open", open).is_err());
    viewer.close(&runtime);
    host.close(&runtime);
}
