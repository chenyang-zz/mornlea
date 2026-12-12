use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AnyThread, MainThreadMarker, MainThreadOnly, define_class, extern_conformance, msg_send,
};
use objc2_foundation::{NSData, NSDictionary, NSHTTPURLResponse, NSString};
use objc2_web_kit::{WKURLSchemeHandler, WKURLSchemeTask, WKWebView};

/// 内嵌菜单前端资产(vite build 产物,dist 入库)。字体是唯一白名单二进制
/// 资产(OFL-1.1,见 frontend/src/ui/fonts/),经本表与 html/js/css 一同
/// 内嵌供给。
static EMBEDDED_INDEX_HTML: &[u8] = include_bytes!("../../frontend/dist/index.html");
static EMBEDDED_INDEX_JS: &[u8] = include_bytes!("../../frontend/dist/assets/index.js");
static EMBEDDED_INDEX_CSS: &[u8] = include_bytes!("../../frontend/dist/assets/index.css");
static EMBEDDED_PIXEL_FONT: &[u8] =
    include_bytes!("../../frontend/dist/assets/fusion-pixel-12px-proportional-zh_hans.ttf.woff2");

/// 页面入口 URL;host 仅为命名空间,path 才是资产寻址依据。
pub(super) const ENTRY_URL: &str = "mornlea://app/index.html";

/// 按 URL path 解析内嵌资产,返回 (字节, MIME)。
///
/// 页面里是相对引用(`./assets/index.js`),因此 path 与入库 dist 相对路径
/// 一一对应;未来新增字体等资产时在此表扩展。未命中返回 None(404)。
fn embedded_asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    match path {
        "/" | "/index.html" => Some((EMBEDDED_INDEX_HTML, "text/html; charset=utf-8")),
        "/assets/index.js" => Some((EMBEDDED_INDEX_JS, "text/javascript; charset=utf-8")),
        "/assets/index.css" => Some((EMBEDDED_INDEX_CSS, "text/css; charset=utf-8")),
        "/assets/fusion-pixel-12px-proportional-zh_hans.ttf.woff2" => {
            Some((EMBEDDED_PIXEL_FONT, "font/woff2"))
        }
        _ => None,
    }
}

// 资产 scheme handler:每个 `mornlea://` 请求从内嵌字节取资产回包;
// 未命中按 404 回应(空体),页面侧表现为加载失败而非挂死。
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    #[name = "MornleaSchemeHandler"]
    pub(super) struct SchemeHandler;

    unsafe impl WKURLSchemeHandler for SchemeHandler {
        #[unsafe(method(webView:startURLSchemeTask:))]
        unsafe fn web_view_start_url_scheme_task(
            &self,
            _web_view: &WKWebView,
            task: &ProtocolObject<dyn WKURLSchemeTask>,
        ) {
            serve_scheme_task(task);
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        unsafe fn web_view_stop_url_scheme_task(
            &self,
            _web_view: &WKWebView,
            _task: &ProtocolObject<dyn WKURLSchemeTask>,
        ) {
            // 页面取消加载(如导航离开):内嵌供给是同步完成的,无在途
            // 异步工作需要撤销。
        }
    }
);

extern_conformance!(
    unsafe impl NSObjectProtocol for SchemeHandler {}
);

impl SchemeHandler {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: 仅在主线程创建(mtm 证明);无状态类以空 ivars 走标准
        // alloc + init 指定初始化器序列。
        let this = mtm.alloc::<Self>().set_ivars(());
        // SAFETY: 调用 NSObject 的指定初始化器;ivars 已在 alloc 后、init 前写入。
        unsafe { msg_send![super(this), init] }
    }
}

/// 回应单个 scheme 任务:同步写响应 + 数据 + finish,零磁盘零网络。
fn serve_scheme_task(task: &ProtocolObject<dyn WKURLSchemeTask>) {
    // SAFETY: request 消息只读,WebKit 保证回调期间对象有效。
    let url = unsafe { task.request().URL() };
    let path = url
        .as_ref()
        .and_then(|url| url.path())
        .map_or(String::new(), |path| path.to_string());
    let Some((bytes, mime)) = embedded_asset(&path) else {
        respond_not_found(task, path);
        return;
    };
    let Some(url) = url else { return };
    // SAFETY: task 由 WebKit 传入且当前仍有效;容器类型均为 foundation 值。
    unsafe {
        let header = NSString::from_str("Content-Type");
        let value = NSString::from_str(mime);
        let headers = NSDictionary::from_slices(&[&*header], &[&*value]);
        let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
            NSHTTPURLResponse::alloc(),
            &url,
            200,
            Some(&NSString::from_str("HTTP/1.1")),
            Some(&headers),
        );
        if let Some(response) = response {
            task.didReceiveResponse(&response);
            task.didReceiveData(&NSData::with_bytes(bytes));
            task.didFinish();
        }
    }
}

/// 对未知 path 回 404,不产出任何资产字节。
fn respond_not_found(task: &ProtocolObject<dyn WKURLSchemeTask>, path: String) {
    // SAFETY: request 消息只读,WebKit 保证回调期间对象有效。
    let url = unsafe { task.request().URL() };
    let Some(url) = url else { return };
    // SAFETY: 同 serve_scheme_task;404 只是状态码差异。
    unsafe {
        let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
            NSHTTPURLResponse::alloc(),
            &url,
            404,
            Some(&NSString::from_str("HTTP/1.1")),
            None,
        );
        let Some(response) = response else { return };
        task.didReceiveResponse(&response);
        task.didReceiveData(&NSData::with_bytes(
            format!("mornlea: 未知资产 {path}").as_bytes(),
        ));
        task.didFinish();
    }
}
