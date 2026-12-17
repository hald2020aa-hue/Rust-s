#![cfg(target_os = "android")]
mod platform;

use al_suraa_core::{
    direct, discover, normalize, session::Session, shared_links, with_type, Media,
};
use slint::ComponentHandle;
use std::{io::Read, time::Duration};

slint::include_modules!();

fn resolve(text: &str) -> Result<Media, &'static str> {
    let url = normalize(text).ok_or("الرابط غير صالح؛ استخدم رابط HTTP أو HTTPS.")?;
    if let Some(media) = direct(url.clone()) {
        return Ok(media);
    }

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5
                || normalize(attempt.url().as_str()).is_none()
                || attempt.previous().last().is_some_and(|prev| {
                    prev.scheme() == "https" && attempt.url().scheme() != "https"
                })
            {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| "تعذّر إعداد الاتصال.")?;
    let response = client.get(url).send().map_err(|_| "تعذّر الاتصال بالموقع.")?;
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err("الموقع رفض الوصول العام. هذه النسخة لا تتجاوز تسجيل الدخول.");
    }
    if !response.status().is_success() {
        return Err("الموقع لم يُرجع صفحة صالحة.");
    }
    let url = response.url().clone();
    let ct = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if let Some(media) = with_type(url.clone(), ct) {
        return Ok(media);
    }
    if !ct.starts_with("text/html") && !ct.starts_with("application/xhtml+xml") {
        return Err("الرابط لا يشير إلى فيديو أو صوت مدعوم.");
    }
    const LIMIT: u64 = 1_048_576;
    let mut bytes = Vec::new();
    response
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "تعذّرت قراءة الصفحة.")?;
    if bytes.len() as u64 > LIMIT {
        return Err("الصفحة أكبر من حد المعاينة.");
    }
    discover(&url, &String::from_utf8_lossy(&bytes))
        .into_iter()
        .next()
        .ok_or("لم أجد وسائط عامة قابلة للتنزيل في هذه الصفحة.")
}

fn submit(app: &platform::Android, text: &str) -> Result<(), &'static str> {
    let media = resolve(text)?;
    app.enqueue(&media)
        .map(|_| ())
        .map_err(|_| "تعذّر حفظ التنزيل في أندرويد.")
}

fn authorized_request(
    client: &reqwest::blocking::Client,
    origin: &reqwest::Url,
    url: &reqwest::Url,
    session: &Session,
) -> Result<(reqwest::blocking::Response, bool), &'static str> {
    let public = client
        .get(url.clone())
        .send()
        .map_err(|_| "تعذّر الاتصال بالموقع.")?;
    // Only a login challenge can use this user-supplied file. Do not retry 403 or CAPTCHA with it.
    if public.status().as_u16() != 401 {
        return Ok((public, false));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let cookie = session
        .header_for(origin, url, now)
        .ok_or("الجلسة غير صالحة لهذا الرابط أو انتهت.")?;
    let mut value =
        reqwest::header::HeaderValue::from_str(&cookie).map_err(|_| "ملف الجلسة غير صالح.")?;
    value.set_sensitive(true);
    let signed = client
        .get(url.clone())
        .header(reqwest::header::COOKIE, value)
        .send()
        .map_err(|_| "تعذّر تسجيل الجلسة في الموقع.")?;
    Ok((signed, true))
}

fn submit_with_session(
    app: &platform::Android,
    text: &str,
    input: &str,
) -> Result<&'static str, &'static str> {
    let session = Session::from_netscape(input);
    if input.trim().is_empty() {
        return submit(app, text).map(|_| "أُضيف إلى تنزيلات أندرويد.");
    }
    if session.is_empty() {
        return Err("لم أجد Cookies صالحة بصيغة Netscape.");
    }
    let origin = normalize(text).ok_or("الرابط غير صالح.")?;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(900))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "تعذّر إعداد الاتصال.")?;

    let mut current = origin.clone();
    for _ in 0..4 {
        let (response, used_session) = authorized_request(&client, &origin, &current, &session)?;
        if response.status().is_redirection() && !used_session {
            let loc = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|h| h.to_str().ok())
                .ok_or("رابط التحويل غير صالح.")?;
            let next = current
                .join(loc)
                .ok()
                .and_then(|u| normalize(u.as_str()))
                .ok_or("رابط التحويل غير صالح.")?;
            if current.scheme() == "https" && next.scheme() != "https" {
                return Err("التحويل غير آمن.");
            }
            current = next;
            continue;
        }
        if !response.status().is_success() {
            return Err("لم يقبل الموقع الطلب أو الجلسة.");
        }
        let mime = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let is_html = mime.starts_with("text/html") || mime.starts_with("application/xhtml+xml");
        if !is_html {
            let media = with_type(current.clone(), mime)
                .or_else(|| {
                    if mime == "application/octet-stream" {
                        direct(current.clone())
                    } else {
                        None
                    }
                })
                .ok_or("هذا النوع من الوسائط غير مدعوم.")?;
            if used_session {
                let owned_type = mime.split(';').next().unwrap_or("").to_owned();
                return app
                    .save_media(media.extension, &owned_type, response)
                    .map(|_| "حُفظ الملف في مجلد التنزيلات.")
                    .map_err(|_| "تعذّر حفظ الملف في مجلد التنزيلات.");
            }
            return app
                .enqueue(&media)
                .map(|_| "أُضيف إلى تنزيلات أندرويد.")
                .map_err(|_| "تعذّر إضافة التنزيل.");
        }
        let mut page = Vec::new();
        response
            .take(1_048_577)
            .read_to_end(&mut page)
            .map_err(|_| "تعذّرت قراءة الصفحة.")?;
        if page.len() > 1_048_576 {
            return Err("الصفحة أكبر من حد المعاينة.");
        }
        current = discover(&current, &String::from_utf8_lossy(&page))
            .into_iter()
            .next()
            .ok_or("لم أجد ملف فيديو أو صوت متاحًا في هذه الصفحة.")?
            .url;
    }
    Err("تجاوز الرابط عدد التحويلات المسموح به.")
}

#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    platform::startup_log("NativeActivity started");
    let Ok(android) = platform::Android::new(&app) else {
        platform::startup_log("JNI Activity initialization failed");
        return;
    };
    let (shared, instant) = match android.incoming() {
        Ok(input) => input,
        Err(_) => {
            android.clear_exception();
            platform::startup_log("Ignoring invalid sharing input");
            (String::new(), false)
        }
    };
    let links = shared_links(&shared);

    if instant && android.instant_enabled().unwrap_or(false) {
        // No window or format card. Direct links are handed to Android immediately.
        // If a page must be resolved, keep this activity alive only until enqueued.
        let result = links
            .iter()
            .filter(|url| submit(&android, url.as_str()).is_ok())
            .count();
        if result > 0 {
            let _ = android.finish();
            return;
        }
        // Keep the normal UI visible when instant submission fails so the error is not silent.
    }

    if slint::android::init(app).is_err() {
        platform::startup_log("Slint platform initialization failed");
        return;
    }
    platform::startup_log("Slint platform initialized");
    let Ok(ui) = MainWindow::new() else {
        platform::startup_log("Creating the main window failed");
        return;
    };
    if let Some(url) = links.first() {
        ui.set_link(url.as_str().into());
    }
    if instant {
        ui.set_status("تعذّر التنزيل الفوري. يمكنك مراجعة الرابط وإعادة المحاولة.".into());
    } else if links.len() > 1 {
        ui.set_status("تم فتح أول رابط. لتحديد دفعة، استخدم خيار التنزيل الفوري.".into());
    }
    if !instant && links.is_empty() && !Session::from_netscape(&shared).is_empty() {
        ui.set_session_text(shared.into());
        ui.set_status("استُوردت الجلسة لهذه النافذة فقط. أضف رابط HTTPS للموقع نفسه.".into());
    }
    ui.set_instant_enabled(android.instant_enabled().unwrap_or(false));

    let action = android.clone();
    let config = ui.as_weak();
    ui.on_toggle_instant(move |enable| {
        if let Some(ui) = config.upgrade() {
            match action.set_instant(enable) {
                Ok(()) => {
                    ui.set_instant_enabled(enable);
                    ui.set_status(
                        if enable {
                            "أصبح خيار التنزيل الفوري متاحًا عند فتح قائمة مشاركة جديدة."
                        } else {
                            "أُخفي خيار التنزيل الفوري."
                        }
                        .into(),
                    );
                }
                Err(_) => ui.set_status("تعذّر تحديث خيار المشاركة.".into()),
            }
        }
    });

    let result_ui = ui.as_weak();
    ui.on_download_url(move |text| {
        let text = text.to_string();
        let session = if let Some(ui) = result_ui.upgrade() {
            if ui.get_busy() {
                return;
            }
            ui.set_busy(true);
            ui.set_status("جارٍ فحص الرابط…".into());
            ui.get_session_text().to_string()
        } else {
            return;
        };
        let action = android.clone();
        let result_ui = result_ui.clone();
        std::thread::spawn(move || {
            let result = submit_with_session(&action, text.as_str(), &session);
            let _ = result_ui.upgrade_in_event_loop(move |ui| {
                ui.set_busy(false);
                ui.set_status(result.unwrap_or_else(|err| err).into());
            });
        });
    });
    platform::startup_log("Starting the main window event loop");
    if ui.run().is_err() {
        platform::startup_log("The window event loop returned an error");
    }
}
