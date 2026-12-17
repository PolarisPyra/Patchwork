//! What `WebKit` tells of its pages, and asks about them.

// Rust guideline compliant 2026-10-09

use std::rc::{Rc, Weak};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol};
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSEventModifierFlags, NSModalResponse, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{NSArray, NSError, NSHTTPURLResponse, NSString, NSURL, NSURLErrorCancelled};
use objc2_web_kit::{
    WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKNavigationType,
    WKOpenPanelParameters, WKPermissionDecision, WKScriptMessage, WKScriptMessageHandler,
    WKSecurityOrigin, WKUIDelegate, WKUserContentController, WKWebView, WKWebViewConfiguration,
    WKWindowFeatures,
};
use serde_json::{Value, json};

use super::dialog::{Decide, Dialog, Kind};
use super::{ABORTED, Engine, FRAME, Tab};

/// `WebKit`'s own number for a load that a policy ended, as one that would be a download.
const POLICY_ENDED_LOAD: isize = 102;

/// What a navigation names as the button when it was the wheel: a bit for each, from the left.
const WHEEL_BUTTON: isize = 1 << 2;

/// What a page may go to. Others are for apps, which a page is not to open unasked.
const SCHEMES: [&str; 6] = ["about", "blob", "data", "file", "http", "https"];

/// The events a page's own script tells, as the rest is told from here.
const HEARD: [&str; 7] = [
    "Runtime.consoleAPICalled",
    "Runtime.exceptionThrown",
    "Log.entryAdded",
    "Network.requestWillBeSent",
    "Network.responseReceived",
    "Network.loadingFailed",
    "Page.navigatedWithinDocument",
];

define_class!(
    // SAFETY: an object may be subclassed, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PatchworkPageDelegate"]
    #[ivars = Weak<Engine>]
    pub(super) struct Delegate;

    // SAFETY: the protocol asks for nothing that an object does not have.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the methods have the types the protocol gives them.
    unsafe impl WKScriptMessageHandler for Delegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn heard(&self, _: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: the message is whole, and read on the thread it came in on.
            let (view, body) = unsafe { (message.webView(), message.body()) };
            let said = body
                .downcast_ref::<NSString>()
                .and_then(|said| serde_json::from_str::<(String, Value)>(&said.to_string()).ok());
            if let (Some(view), Some((method, params))) = (view, said)
                && HEARD.contains(&method.as_str())
                && let Some((_, tab)) = self.page(&view)
            {
                tab.links.tell(&method, &params);
            }
        }
    }

    // SAFETY: the methods have the types the protocol gives them.
    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn may_go(
            &self,
            view: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let goes = self
                .page(view)
                .is_some_and(|(engine, tab)| engine.lets_go(&tab, action));
            decide.call((if goes {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn may_come(
            &self,
            view: &WKWebView,
            came: &WKNavigationResponse,
            decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            // SAFETY: the response is whole, and read on the thread it came in on.
            let (shows, main, response) = unsafe {
                (
                    came.canShowMIMEType(),
                    came.isForMainFrame(),
                    came.response(),
                )
            };
            if main
                && let Some((_, tab)) = self.page(view)
                && let Ok(response) = response.downcast::<NSHTTPURLResponse>()
            {
                tab.links.tell(
                    "Network.responseReceived",
                    &json!({
                        "requestId": tab.document_id(),
                        "response": {"status": response.statusCode()},
                    }),
                );
            }
            decide.call((if shows {
                WKNavigationResponsePolicy::Allow
            } else {
                WKNavigationResponsePolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn started(&self, view: &WKWebView, _: Option<&WKNavigation>) {
            if let Some((_, tab)) = self.page(view) {
                tab.loads("Page.frameStartedLoading");
            }
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn came(&self, view: &WKWebView, navigation: Option<&WKNavigation>) {
            if let Some((_, tab)) = self.page(view) {
                tab.arrive(navigation, None);
                tab.links.tell(
                    "Page.frameNavigated",
                    &json!({"frame": {"id": FRAME, "url": tab.url()}}),
                );
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, view: &WKWebView, _: Option<&WKNavigation>) {
            if let Some((_, tab)) = self.page(view) {
                tab.links.tell("Page.loadEventFired", &json!({}));
                tab.loads("Page.frameStoppedLoading");
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn broke(&self, view: &WKWebView, _: Option<&WKNavigation>, _: &NSError) {
            if let Some((_, tab)) = self.page(view) {
                tab.loads("Page.frameStoppedLoading");
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed(&self, view: &WKWebView, navigation: Option<&WKNavigation>, error: &NSError) {
            if let Some((_, tab)) = self.page(view) {
                tab.missed(navigation, error);
            }
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn crashed(&self, view: &WKWebView) {
            if let Some((_, tab)) = self.page(view) {
                log::warn!("a web engine's process ended");
                tab.arrive(None, Some("The page stopped working"));
                tab.explain(
                    &tab.url(),
                    "This page stopped working",
                    "Reload it to try again.",
                );
            }
        }
    }

    // SAFETY: the methods have the types the protocol gives them.
    unsafe impl WKUIDelegate for Delegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn opened(
            &self,
            view: &WKWebView,
            settings: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            self.page(view).map(|(engine, tab)| {
                // WebKit loads the page into the view it is given here.
                let new = engine.make(settings, Some(tab.id.clone()), false);
                tab.links.tell("Page.windowOpen", &json!({"url": address(action)}));
                new.view.clone()
            })
        }

        #[unsafe(method(webViewDidClose:))]
        fn closed(&self, view: &WKWebView) {
            if let Some((engine, tab)) = self.page(view) {
                engine.close_page(&tab.id);
            }
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alerts(
            &self,
            view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn()>,
        ) {
            let done = done.copy();
            let decide: Decide = Box::new(move |_, _| done.call(()));
            self.ask(view, frame, Kind::Alert, message, None, decide);
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirms(
            &self,
            view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(Bool)>,
        ) {
            let done = done.copy();
            let decide: Decide = Box::new(move |accept, _| done.call((Bool::new(accept),)));
            self.ask(view, frame, Kind::Confirm, message, None, decide);
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompts(
            &self,
            view: &WKWebView,
            message: &NSString,
            text: Option<&NSString>,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let done = done.copy();
            let decide: Decide = Box::new(move |accept, text| {
                let text = text
                    .filter(|_| accept)
                    .map(|text| NSString::from_str(&text));
                done.call((text
                    .as_deref()
                    .map_or(std::ptr::null_mut(), |text| {
                        std::ptr::from_ref(text).cast_mut()
                    }),));
            });
            self.ask(view, frame, Kind::Prompt, message, text, decide);
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn chooses(
            &self,
            view: &WKWebView,
            how: &WKOpenPanelParameters,
            _: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let Some((engine, tab)) = self.page(view) else {
                return done.call((std::ptr::null_mut(),));
            };
            if let Some(files) = tab.files.take() {
                let urls: Vec<_> = files
                    .paths
                    .iter()
                    .map(|path| NSURL::fileURLWithPath(&NSString::from_str(path)))
                    .collect();
                done.call((Retained::as_ptr(&NSArray::from_retained_slice(&urls)).cast_mut(),));
                return (files.answer)(Ok(json!({})));
            }
            let over = engine.has_lent(&tab).then(|| view.window()).flatten();
            let Some(over) = over else {
                // There is nobody to choose.
                return done.call((std::ptr::null_mut(),));
            };
            let panel = NSOpenPanel::openPanel(self.mtm());
            // SAFETY: the request is whole, and read on the thread it came in on.
            unsafe { panel.setAllowsMultipleSelection(how.allowsMultipleSelection()) };
            // SAFETY: as above.
            unsafe { panel.setCanChooseDirectories(how.allowsDirectories()) };
            let (done, chosen) = (done.copy(), panel.clone());
            let ended = RcBlock::new(move |response: NSModalResponse| {
                let urls = (response == NSModalResponseOK).then(|| chosen.URLs());
                done.call((urls.as_ref().map_or(std::ptr::null_mut(), |urls| {
                    Retained::as_ptr(urls).cast_mut()
                }),));
            });
            panel.beginSheetModalForWindow_completionHandler(&over, &ended);
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn captures(
            &self,
            _: &WKWebView,
            _: &WKSecurityOrigin,
            _: &WKFrameInfo,
            _: WKMediaCaptureType,
            decide: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decide.call((WKPermissionDecision::Deny,));
        }
    }
);

/// The address `action` goes to.
fn address(action: &WKNavigationAction) -> String {
    // SAFETY: the action is whole, and read on the thread it came in on.
    unsafe { action.request() }
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
        .unwrap_or_default()
}

impl Delegate {
    pub(super) fn new(main: MainThreadMarker, engine: Weak<Engine>) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(engine);
        // SAFETY: this is how an object is made.
        unsafe { msg_send![super(this), init] }
    }

    /// The engine the pages are of, unless they were closed.
    pub(super) fn engine(&self) -> &Weak<Engine> {
        self.ivars()
    }

    /// The page `view` shows, and its engine.
    fn page(&self, view: &WKWebView) -> Option<(Rc<Engine>, Rc<Tab>)> {
        let engine = self.engine().upgrade()?;
        let tab = engine.tab_of(view)?;
        Some((engine, tab))
    }

    /// Has the page in `view` wait for an answer, which the person gives when they see it.
    fn ask(
        &self,
        view: &WKWebView,
        frame: &WKFrameInfo,
        kind: Kind,
        message: &NSString,
        text: Option<&NSString>,
        decide: Decide,
    ) {
        // SAFETY: the frame is whole, and read on the thread it came in on.
        let host = unsafe { frame.securityOrigin().host() }.to_string();
        // A question nobody takes is answered when it is dropped.
        let dialog = Dialog {
            kind,
            from: if host.is_empty() {
                "This page".into()
            } else {
                host
            },
            message: message.to_string(),
            text: text.map(ToString::to_string).unwrap_or_default(),
            decide: Some(decide),
            sheet: None,
        };
        if let Some((engine, tab)) = self.page(view) {
            tab.ask(dialog);
            if engine.has_lent(&tab) {
                tab.present();
            }
        }
    }
}

impl Engine {
    /// Whether `tab` is to do `action` itself.
    fn lets_go(&self, tab: &Rc<Tab>, action: &WKNavigationAction) -> bool {
        // SAFETY: the action is whole, and read on the thread it came in on.
        let (kind, keys, button, main, request) = unsafe {
            (
                action.navigationType(),
                action.modifierFlags(),
                action.buttonNumber(),
                action.targetFrame().map(|frame| frame.isMainFrame()),
                action.request(),
            )
        };
        let url = address(action);
        let scheme = url.split(':').next().unwrap_or_default();
        if !SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()) {
            log::info!("a page was kept from opening an app");
            return false;
        }
        let aside = keys.contains(NSEventModifierFlags::Command) || button == WHEEL_BUTTON;
        if kind == WKNavigationType::LinkActivated && aside {
            let new = self.make(&self.settings, Some(tab.id.clone()), true);
            new.load(&request);
            tab.links.tell("Page.windowOpen", &json!({"url": url}));
            return false;
        }
        if main == Some(true) && !tab.explaining.take() {
            tab.documents.set(tab.documents.get() + 1);
            let method = request.HTTPMethod();
            tab.links.tell(
                "Network.requestWillBeSent",
                &json!({
                    "requestId": tab.document_id(),
                    "request": {
                        "method": method.map_or_else(|| "GET".into(), |method| method.to_string()),
                        "url": url,
                    },
                    "type": "Document",
                }),
            );
        }
        true
    }
}

impl Tab {
    /// What the request for the last document is called.
    fn document_id(&self) -> String {
        format!("document-{}", self.documents.get())
    }

    fn loads(&self, event: &str) {
        self.links.tell(event, &json!({"frameId": FRAME}));
    }

    /// Takes in that a page did not come.
    fn missed(&self, navigation: Option<&WKNavigation>, error: &NSError) {
        let aborted = error.code() == NSURLErrorCancelled
            || (error.code() == POLICY_ENDED_LOAD
                && error.domain().to_string() == "WebKitErrorDomain");
        let reason = if aborted {
            ABORTED.to_string()
        } else {
            error.localizedDescription().to_string()
        };
        self.links.tell(
            "Network.loadingFailed",
            &json!({"requestId": self.document_id(), "errorText": reason}),
        );
        let wanted = error
            .userInfo()
            .objectForKey(objc2_foundation::ns_string!("NSErrorFailingURLStringKey"))
            .and_then(|url| url.downcast::<NSString>().ok())
            .map_or_else(|| self.url(), |url| url.to_string());
        self.arrive(navigation, Some(&reason));
        self.loads("Page.frameStoppedLoading");
        if !aborted {
            self.explain(&wanted, "This page could not be opened", &reason);
        }
    }
}
