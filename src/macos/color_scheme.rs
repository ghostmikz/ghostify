//! Follows the Mac's light or dark setting.
use super::main_thread;
use crate::platform::show_light;
use block2::RcBlock;
use objc2_foundation::{NSDistributedNotificationCenter, NSUserDefaults, ns_string};

fn is_light() -> bool {
    // The setting only exists while the Mac is dark.
    NSUserDefaults::standardUserDefaults()
        .stringForKey(ns_string!("AppleInterfaceStyle"))
        .is_none()
}

pub async fn watch(wake: impl Fn() + Send + 'static) {
    main_thread::run_later(move |_| {
        show_light(is_light(), &wake);
        let changed = RcBlock::new(move |_| show_light(is_light(), &wake));
        unsafe {
            NSDistributedNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(ns_string!("AppleInterfaceThemeChangedNotification")),
                    None,
                    None,
                    &changed,
                );
        }
    });
}
