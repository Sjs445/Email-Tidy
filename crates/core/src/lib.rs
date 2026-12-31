#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// POST to this URL (RFC 8058)
    OneClick(String),
    /// Send an unsubscribe email
    Mailto(String),
    /// The user has to confirm in a browser
    OpenPage(String),
    Unsupported,
}

pub fn classify(list_unsubscribe: Option<&str>, list_unsubscribe_post: Option<&str>) -> Action {
    // URIs sit inside <...>; folded headers can add whitespace to them
    let uris: Vec<String> = list_unsubscribe
        .unwrap_or_default()
        .split('<')
        .skip(1)
        .filter_map(|part| part.split_once('>'))
        .map(|(uri, _)| uri.chars().filter(|c| !c.is_whitespace()).collect())
        .collect();

    let find = |scheme: &str| {
        uris.iter()
            .find(|uri| {
                uri.get(..scheme.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
            })
            .cloned()
    };

    let one_click = list_unsubscribe_post
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("List-Unsubscribe=One-Click"));

    if one_click {
        if let Some(url) = find("https:") {
            return Action::OneClick(url);
        }
    }
    if let Some(address) = find("mailto:") {
        return Action::Mailto(address);
    }
    match find("https:").or_else(|| find("http:")) {
        Some(url) => Action::OpenPage(url),
        None => Action::Unsupported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: &str = "<mailto:u@example.com>, <https://example.com/u?a=1,2>";
    const POST: &str = "List-Unsubscribe=One-Click";

    #[test]
    fn prefers_one_click() {
        assert_eq!(
            classify(Some(BOTH), Some(POST)),
            Action::OneClick("https://example.com/u?a=1,2".into())
        );
    }

    #[test]
    fn uses_mailto_without_post_header() {
        assert_eq!(
            classify(Some(BOTH), None),
            Action::Mailto("mailto:u@example.com".into())
        );
    }

    #[test]
    fn opens_page_for_plain_link() {
        assert_eq!(
            classify(Some("<https://example.com/\r\n u>"), None),
            Action::OpenPage("https://example.com/u".into())
        );
    }

    #[test]
    fn handles_missing_header() {
        assert_eq!(classify(None, Some(POST)), Action::Unsupported);
    }
}
pub mod send;
pub mod gmail;
pub mod history;
pub mod mailbox;
pub mod oauth;
pub mod provider;
pub mod scan;
