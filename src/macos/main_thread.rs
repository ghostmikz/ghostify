//! Icons, media keys and the like only work on the app's first thread.
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventMask};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode};
use std::time::Duration;

pub fn run_later(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if let Some(main) = MainThreadMarker::new() {
            work(main);
        }
    });
}

pub async fn run<T: Send + 'static>(
    work: impl FnOnce(MainThreadMarker) -> T + Send + 'static,
) -> anyhow::Result<T> {
    let (tell, done) = tokio::sync::oneshot::channel();
    run_later(move |main| {
        let _ = tell.send(work(main));
    });
    Ok(done.await?)
}

/// Waits while there is no window. The menu bar icon and the media keys go on working.
pub fn rest(time: Duration) {
    let Some(main) = MainThreadMarker::new() else {
        return std::thread::sleep(time);
    };
    let app = NSApplication::sharedApplication(main);
    let until = NSDate::dateWithTimeIntervalSinceNow(time.as_secs_f64());
    while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
        NSEventMask::Any,
        Some(&until),
        unsafe { NSDefaultRunLoopMode },
        true,
    ) {
        app.sendEvent(&event);
    }
}
