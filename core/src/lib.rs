pub mod session;
use scraper::{Html, Selector};
use std::collections::HashSet;
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub url: Url,
    pub extension: &'static str,
}

pub fn normalize(value: &str) -> Option<Url> {
    let mut url = Url::parse(value.trim()).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

pub fn shared_links(text: &str) -> Vec<Url> {
    let mut found = HashSet::new();
    text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
        .filter_map(|part| {
            let start = part.find("https://").or_else(|| part.find("http://"))?;
            let mut link = part[start..].trim_end_matches(['.', ',', '،', '؛', '。', '>']);
            while link.ends_with(')') && link.matches(')').count() > link.matches('(').count() {
                link = &link[..link.len() - 1];
            }
            normalize(link)
        })
        .filter(|url| found.insert(url.clone()))
        .take(20)
        .collect()
}

fn extension(url: &Url) -> Option<&'static str> {
    let s = url
        .path_segments()?
        .next_back()?
        .rsplit_once('.')?
        .1
        .to_ascii_lowercase();
    match s.as_str() {
        "mp4" => Some("mp4"),
        "webm" => Some("webm"),
        "m4v" => Some("m4v"),
        "mp3" => Some("mp3"),
        "m4a" => Some("m4a"),
        "ogg" => Some("ogg"),
        "opus" => Some("opus"),
        "flac" => Some("flac"),
        "wav" => Some("wav"),
        _ => None,
    }
}

pub fn direct(url: Url) -> Option<Media> {
    Some(Media {
        extension: extension(&url)?,
        url,
    })
}

fn media_extension(mime: &str) -> Option<&'static str> {
    match mime.split(';').next()?.trim().to_ascii_lowercase().as_str() {
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" | "audio/x-m4a" => Some("m4a"),
        "audio/ogg" => Some("ogg"),
        "audio/opus" => Some("opus"),
        "audio/flac" => Some("flac"),
        "audio/wav" | "audio/x-wav" => Some("wav"),
        _ => None,
    }
}

pub fn with_type(url: Url, mime: &str) -> Option<Media> {
    Some(Media {
        extension: media_extension(mime)?,
        url,
    })
}

/// Public, unencrypted progressive media only. Do not interpret scripts or embedded players.
pub fn discover(base: &Url, html: &str) -> Vec<Media> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("video[src],audio[src],video source[src],audio source[src],meta[property^='og:video'],meta[property^='og:audio']").unwrap();
    let mut seen = HashSet::new();
    doc.select(&sel)
        .filter_map(|el| {
            let node = el.value();
            let link = if node.name() == "meta" {
                if !matches!(
                    node.attr("property")?,
                    "og:video"
                        | "og:video:url"
                        | "og:video:secure_url"
                        | "og:audio"
                        | "og:audio:url"
                        | "og:audio:secure_url"
                ) {
                    return None;
                }
                node.attr("content")?
            } else {
                node.attr("src")?
            };
            let joined = base.join(link.trim()).ok()?;
            let url = normalize(joined.as_str())?;
            if base.scheme() == "https" && url.scheme() != "https" {
                return None;
            }
            let ext = extension(&url).or_else(|| media_extension(node.attr("type")?))?;
            seen.insert(url.clone()).then_some(Media {
                url,
                extension: ext,
            })
        })
        .take(12)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_text_and_preserves_signed_query() {
        let urls = shared_links("شاهد (https://example.com/a_(1).mp4?sig=a%2Fb) https://example.com/a_(1).mp4?sig=a%2Fb،");
        assert_eq!(urls.len(), 1);
        assert_eq!(urls[0].query(), Some("sig=a%2Fb"));
    }
    #[test]
    fn local_files_and_url_credentials_are_not_accepted() {
        for s in [
            "file:///sdcard/v.mp4",
            "javascript:alert(1)",
            "https://name:pw@example.com/movie.mp4",
        ] {
            assert!(normalize(s).is_none());
        }
    }
    #[test]
    fn extractor_ignores_streaming_manifests_scripts_and_downgrade() {
        let base = normalize("https://example.com/watch/1").unwrap();
        let results = discover(
            &base,
            r#"<script>src='/evil.mp4'</script>
          <video src="/a.m3u8"></video><meta property="og:video" content="http://example.com/unsafe.mp4">
          <video><source src="/s?id=2&amp;sig=tok" type="video/mp4"></video>
          <audio src="/a.opus"></audio><meta property="og:audio" content="/a.opus">"#,
        );
        assert_eq!(
            results.iter().map(|m| m.extension).collect::<Vec<_>>(),
            ["mp4", "opus"]
        );
        assert_eq!(results[0].url.query(), Some("id=2&sig=tok"));
    }
    #[test]
    fn content_type_without_extension_and_false_suffixes() {
        let url = normalize("https://example.org/asset?id=123").unwrap();
        assert_eq!(
            with_type(url, "audio/mpeg; charset=binary")
                .unwrap()
                .extension,
            "mp3"
        );
        assert!(direct(normalize("https://example.org/page?title=photo.mp4").unwrap()).is_none());
    }
}
