// SPDX-License-Identifier: Apache-2.0
//! Check for updates, the Mac part: the one network request the program makes, and opening a release page in the person's own
//! browser. The words and the rules are in `openstage_express_core::updates`; docs/update-check.md says what and why.
//!
//! The request is made with the Mac's own HTTPS code (`NSURLSession`), so no web library is added to the program: HTTPS only, the
//! certificate checked by the Mac, no redirect followed (the session's delegate refuses every one), no cookies, no cache, nothing
//! kept on disk (an ephemeral session), at most 2 MB read (the request is cancelled past that), 15 seconds for each wait and 30 for
//! the whole. It carries a plain name for the program and asks for the public list; nothing about the person, their guides or their
//! computer is sent. This file is the only one in Express allowed to use `NSURLSession` (tools/check_rules.py).
//!
//! `update-check.txt` with `off` turns the check off, as on Windows. In the app it is looked for in `Contents/Resources` (a file that
//! is not a program, put in `Contents/MacOS`, would break the app's signature), and beside the program too.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSString, NSURLRequest, NSURLRequestCachePolicy,
    NSURLSession, NSURLSessionConfiguration, NSURLSessionDataDelegate, NSURLSessionDataTask, NSURLSessionDelegate,
    NSURLSessionTask, NSURLSessionTaskDelegate, NSURL,
};
use openstage_express_core::updates::{
    answer, is_release_page, release, turned_off, UpdateAnswer, RELEASES_API_HOST, RELEASES_API_PATH,
};

const USER_AGENT: &str = "OpenStageCaptureExpress-update-check";
/// The most of an answer that is read.
const MOST: usize = 2 * 1024 * 1024;
/// How long each wait may take (connecting, and each pause in the answer).
const TIMEOUT_EACH: f64 = 15.0;
/// How long the whole request may take.
const TIMEOUT_ALL: f64 = 30.0;

const UNREACHABLE: &str =
    "GitHub could not be reached. Check the internet connection, or look at the releases page later.";

/// The folders `update-check.txt` may be in: the app's `Contents/Resources` when Express runs from its app, and the program's own
/// folder.
fn switch_folders(program_dir: Option<&Path>) -> Vec<std::path::PathBuf> {
    let Some(dir) = program_dir else { return Vec::new() };
    let mut folders = Vec::new();
    if dir.file_name().is_some_and(|n| n == "MacOS") {
        if let Some(contents) = dir.parent() {
            folders.push(contents.join("Resources"));
        }
    }
    folders.push(dir.to_path_buf());
    folders
}

/// Check now, as Help > Check for updates asks. `program_dir` is the folder of the program.
pub fn check(program_dir: Option<&Path>) -> UpdateAnswer {
    if turned_off(None) || switch_folders(program_dir).iter().any(|d| turned_off(Some(d))) {
        return UpdateAnswer::off();
    }
    match get(RELEASES_API_HOST, RELEASES_API_PATH) {
        Ok(text) => answer(release(), &text),
        Err(message) => UpdateAnswer::error(message),
    }
}

/// Open a page of Express's releases in the person's own browser. Any other address is not opened.
pub fn open_release_page(url: &str) -> bool {
    if !is_release_page(url) {
        return false;
    }
    crate::system::open_address(url)
}

/// The status and the body of an answer, or why there is none.
type Answer = Result<(isize, Vec<u8>), String>;

/// What the delegate collects.
pub struct Collected {
    body: Mutex<Vec<u8>>,
    too_big: AtomicBool,
    done: Mutex<Option<Sender<Answer>>>,
}

define_class!(
    /// The session's delegate: it refuses every redirect, keeps at most [`MOST`] bytes, and says when the request is over.
    #[unsafe(super(NSObject))]
    #[name = "OpenStageExpressUpdateRequest"]
    #[ivars = Collected]
    struct Request;

    unsafe impl NSObjectProtocol for Request {}

    unsafe impl NSURLSessionDelegate for Request {}

    unsafe impl NSURLSessionTaskDelegate for Request {
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn will_redirect(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            _response: &NSHTTPURLResponse,
            _request: &NSURLRequest,
            completion_handler: &block2::DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            // No request: the redirect is not followed, and the answer is the redirect itself (a 3xx, reported as an error).
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn did_complete(&self, _session: &NSURLSession, task: &NSURLSessionTask, error: Option<&NSError>) {
            let ivars = self.ivars();
            let result = if ivars.too_big.load(Ordering::Acquire) {
                Err("The list of releases was larger than expected, so it was not read.".to_string())
            } else if error.is_some() {
                Err(UNREACHABLE.to_string())
            } else {
                let status = task
                    .response()
                    .and_then(|r| r.downcast::<NSHTTPURLResponse>().ok())
                    .map(|r| r.statusCode())
                    .unwrap_or(0);
                let body = std::mem::take(&mut *ivars.body.lock().unwrap_or_else(|e| e.into_inner()));
                Ok((status, body))
            };
            if let Some(tx) = ivars.done.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = tx.send(result);
            }
        }
    }

    unsafe impl NSURLSessionDataDelegate for Request {
        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn did_receive(&self, _session: &NSURLSession, data_task: &NSURLSessionDataTask, data: &NSData) {
            let ivars = self.ivars();
            let mut body = ivars.body.lock().unwrap_or_else(|e| e.into_inner());
            if body.len() + data.length() > MOST {
                ivars.too_big.store(true, Ordering::Release);
                body.clear();
                data_task.cancel();
                return;
            }
            body.extend_from_slice(&data.to_vec());
        }
    }
);

impl Request {
    fn new(done: Sender<Answer>) -> Retained<Request> {
        let this = Request::alloc().set_ivars(Collected {
            body: Mutex::new(Vec::new()),
            too_big: AtomicBool::new(false),
            done: Mutex::new(Some(done)),
        });
        unsafe { msg_send![super(this), init] }
    }
}

/// GET https://host/path, and the answer as text.
fn get(host: &str, path: &str) -> Result<String, String> {
    let address = format!("https://{host}{path}");
    let url = NSURL::URLWithString(&NSString::from_str(&address)).ok_or_else(|| UNREACHABLE.to_string())?;

    let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    configuration.setTimeoutIntervalForRequest(TIMEOUT_EACH);
    configuration.setTimeoutIntervalForResource(TIMEOUT_ALL);
    configuration.setHTTPShouldSetCookies(false);
    configuration.setHTTPCookieStorage(None);
    configuration.setURLCache(None);
    configuration.setRequestCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);

    let request = NSMutableURLRequest::requestWithURL(&url);
    request.setHTTPShouldHandleCookies(false);
    request.setValue_forHTTPHeaderField(Some(&NSString::from_str(USER_AGENT)), &NSString::from_str("User-Agent"));
    request.setValue_forHTTPHeaderField(
        Some(&NSString::from_str("application/vnd.github+json")),
        &NSString::from_str("Accept"),
    );

    let (tx, rx) = mpsc::channel();
    let delegate = Request::new(tx);
    let session = unsafe {
        NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
            &configuration,
            Some(ProtocolObject::from_ref(&*delegate)),
            None,
        )
    };
    let task = session.dataTaskWithRequest(&request);
    task.resume();
    // A little longer than the session's own limit, so the session's answer comes first.
    let outcome = rx.recv_timeout(Duration::from_secs_f64(TIMEOUT_ALL + 5.0));
    // The session keeps its delegate until it is let go.
    session.invalidateAndCancel();
    let (status, body) = match outcome {
        Ok(result) => result?,
        Err(_) => return Err(UNREACHABLE.to_string()),
    };
    if status != 200 {
        return Err(format!(
            "GitHub answered with an error ({status}). Try again later, or look at the releases page."
        ));
    }
    String::from_utf8(body).map_err(|_| "The list of releases could not be read.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openstage_express_core::updates::UpdateState;

    #[test]
    fn only_a_release_page_is_ever_opened() {
        for bad in ["https://example.org", "file:///System/Applications/Calculator.app", "", "javascript:alert(1)"] {
            assert!(!open_release_page(bad), "{bad}");
        }
    }

    #[test]
    fn turned_off_it_asks_nothing_of_the_network() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("update-check.txt"), "off").unwrap();
        assert_eq!(check(Some(dir.path())).state, UpdateState::Off);
    }

    #[test]
    fn in_the_app_the_switch_is_looked_for_in_its_resources() {
        let app = tempfile::tempdir().unwrap();
        let program = app.path().join("Contents").join("MacOS");
        let resources = app.path().join("Contents").join("Resources");
        std::fs::create_dir_all(&program).unwrap();
        std::fs::create_dir_all(&resources).unwrap();
        assert_eq!(switch_folders(Some(&program)), vec![resources.clone(), program.clone()]);
        std::fs::write(resources.join("update-check.txt"), "off").unwrap();
        assert_eq!(check(Some(&program)).state, UpdateState::Off);
        assert!(switch_folders(None).is_empty());
    }

    /// Reaches GitHub, so it is run only by hand: `cargo test -p openstage-express-mac -- --ignored`. It sends nothing but the
    /// request for the public list.
    #[test]
    #[ignore = "reaches GitHub over the network"]
    fn the_real_list_is_read_and_a_redirect_is_not_followed() {
        let text = get(RELEASES_API_HOST, RELEASES_API_PATH).expect("the list of releases");
        assert_eq!(answer("0.1.0-alpha.1", &text).state, UpdateState::Newer, "alpha 1 is older than what is published");
        let said = get("github.com", "/jasonswrench-beep/openstage-capture-express/releases/latest").unwrap_err();
        assert!(said.contains("(302)"), "{said}");
    }
}
