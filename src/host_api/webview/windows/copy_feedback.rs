//! Register notification-only messages on the document and each WebView2 child frame.
use super::super::copy_feedback::Feedback;
use super::*;

#[derive(Clone)]
struct Receiver {
    feedback: Feedback,
    parent: HWND,
    closing: Rc<Cell<bool>>,
}

impl Receiver {
    fn receive(&self, args: Option<ICoreWebView2WebMessageReceivedEventArgs>) {
        if self.closing.get() {
            return;
        }
        let Some(args) = args else { return };
        let mut text = PWSTR::null();
        // SAFETY: the event args are live on this GUI thread. Only strings are accepted.
        if unsafe { args.TryGetWebMessageAsString(&mut text) }.is_err() {
            return;
        }
        if self.feedback.report(&take_pwstr(text)) {
            // SAFETY: the owning view is still open. Request a paint on its winit parent.
            unsafe {
                if !RedrawWindow(Some(self.parent), None, None, RDW_INTERNALPAINT).as_bool() {
                    tracing::warn!("Clipboard feedback will wait for the next frame");
                }
            }
        }
    }

    fn frame(&self, args: Option<ICoreWebView2FrameCreatedEventArgs>) -> windows::core::Result<()> {
        if self.closing.get() {
            return Ok(());
        }
        let Some(args) = args else { return Ok(()) };
        // SAFETY: the callback owns live frame creation arguments.
        let frame = unsafe { args.Frame()? };
        let mut token = 0;
        if let Ok(frame) = frame.cast::<ICoreWebView2Frame2>() {
            let receiver = self.clone();
            let handler = FrameWebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                receiver.receive(args);
                Ok(())
            }));
            // SAFETY: the frame retains the handler until destruction, without a back reference.
            unsafe { frame.add_WebMessageReceived(&handler, &mut token)? };
        }
        if let Ok(frame) = frame.cast::<ICoreWebView2Frame7>() {
            let receiver = self.clone();
            let handler = FrameChildFrameCreatedEventHandler::create(Box::new(move |_, args| {
                receiver.frame(args)
            }));
            // SAFETY: the handler and frame share the GUI thread.
            unsafe { frame.add_FrameCreated(&handler, &mut token)? };
        }
        Ok(())
    }
}

pub(super) fn install(
    webview: &ICoreWebView2,
    feedback: Feedback,
    parent: HWND,
    closing: Rc<Cell<bool>>,
) -> windows::core::Result<()> {
    let receiver = Receiver {
        feedback,
        parent,
        closing,
    };
    let mut token = 0;
    let main = receiver.clone();
    let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        main.receive(args);
        Ok(())
    }));
    // SAFETY: the WebView retains the handlers on its GUI thread until close.
    unsafe { webview.add_WebMessageReceived(&handler, &mut token)? };
    if let Ok(frames) = webview.cast::<ICoreWebView2_4>() {
        let handler =
            FrameCreatedEventHandler::create(Box::new(move |_, args| receiver.frame(args)));
        // SAFETY: this is the same WebView and thread.
        unsafe { frames.add_FrameCreated(&handler, &mut token)? };
    }
    let script = HSTRING::from(super::super::copy_feedback::script());
    let done =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|result, _| {
            if let Err(error) = result {
                tracing::warn!("WebView copy feedback unavailable: {error}");
            }
            Ok(())
        }));
    // SAFETY: WebView2 copies the source and retains the completion handler.
    unsafe { webview.AddScriptToExecuteOnDocumentCreated(&script, &done) }
}

impl super::PlatformWebView {
    pub(crate) fn take_copy_feedback(&self) -> Option<bool> {
        self.page_feedback.take()
    }
}
