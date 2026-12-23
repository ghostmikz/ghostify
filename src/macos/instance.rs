//! Brings the window back when Ghostify is opened again, from the Dock or by a second copy.
use super::main_thread;
use crate::{core::News, platform::Remote};
use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::NSObject, sel,
};
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSDistributedNotificationCenter,
    ns_string,
};

const CORE_EVENTS: u32 = u32::from_be_bytes(*b"aevt");
const OPEN_AGAIN: u32 = u32::from_be_bytes(*b"rapp");

pub fn raise_running_instance() -> anyhow::Result<()> {
    unsafe {
        NSDistributedNotificationCenter::defaultCenter()
            .postNotificationName_object_userInfo_deliverImmediately(
                ns_string!("dev.ghostmikz.Ghostify.raise"),
                None,
                None,
                true,
            );
    }
    Ok(())
}

define_class!(
    /// Hears clicks on the Dock icon.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Remote]
    struct DockListener;

    impl DockListener {
        #[unsafe(method(openAgain:reply:))]
        fn open_again(&self, _: &NSAppleEventDescriptor, _: &NSAppleEventDescriptor) {
            self.ivars().send_news(News::Raise);
        }
    }
);
impl DockListener {
    fn new(main: MainThreadMarker, remote: Remote) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(remote);
        unsafe { msg_send![super(this), init] }
    }
}

pub fn listen(remote: Remote) {
    main_thread::run_later(move |main| {
        let dock = DockListener::new(main, remote.clone());
        let raise = RcBlock::new(move |_| remote.send_news(News::Raise));
        unsafe {
            let _: () = msg_send![
                &NSAppleEventManager::sharedAppleEventManager(),
                setEventHandler: &*dock,
                andSelector: sel!(openAgain:reply:),
                forEventClass: CORE_EVENTS,
                andEventID: OPEN_AGAIN,
            ];
            NSDistributedNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(ns_string!("dev.ghostmikz.Ghostify.raise")),
                    None,
                    None,
                    &raise,
                );
        }
        // Both listen for as long as the app runs, and neither list keeps its listener alive.
        std::mem::forget(dock);
    });
}
