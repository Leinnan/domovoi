//! Launch Services sends a GetURL Apple Event to the app it starts or wakes.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{ClassType, MainThreadMarker, class, define_class, msg_send, sel};
use objc2_foundation::NSString;

const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DomovoiLinkHandler"]
    struct LinkHandler;

    impl LinkHandler {
        #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
        fn handle_get_url(&self, event: &AnyObject, _reply: &AnyObject) {
            // SAFETY: NSAppleEventManager supplies an NSAppleEventDescriptor.
            let direct: Option<Retained<AnyObject>> = unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
            let url: Option<Retained<NSString>> = direct.and_then(|descriptor| unsafe { msg_send![&*descriptor, stringValue] });
            if let Some(url) = url {
                super::deliver(&url.to_string());
            }
        }
    }
);

/// Keeps the handler alive until it has been removed from the manager.
pub struct MacLinkHandler {
    manager: Retained<AnyObject>,
    _handler: Retained<LinkHandler>,
}

impl Drop for MacLinkHandler {
    fn drop(&mut self) {
        // SAFETY: the manager owns this registration and the target still lives.
        let () = unsafe {
            msg_send![&*self.manager, removeEventHandlerForEventClass: GET_URL, andEventID: GET_URL]
        };
    }
}

pub fn install_macos_handler(_main_thread: MainThreadMarker) -> MacLinkHandler {
    // SAFETY: the subclass has no ivars and uses NSObject's initializer.
    let handler: Retained<LinkHandler> = unsafe { msg_send![LinkHandler::class(), new] };
    let manager: Retained<AnyObject> =
        unsafe { msg_send![class!(NSAppleEventManager), sharedAppleEventManager] };
    // SAFETY: this is the selector and signature NSAppleEventManager expects.
    let () = unsafe {
        msg_send![&*manager, setEventHandler: &*handler, andSelector: sel!(handleGetURLEvent:withReplyEvent:), forEventClass: GET_URL, andEventID: GET_URL]
    };
    MacLinkHandler {
        manager,
        _handler: handler,
    }
}
