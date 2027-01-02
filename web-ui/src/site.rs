use crate::dom::window;
use crate::dom::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use wasm_bindgen::{JsCast, prelude::*};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::*;

#[derive(Clone)]
struct Entry {
    url: String,
    title: String,
    summary: String,
    category: String,
    keywords: String,
}
thread_local! {static INDEX: RefCell<Option<Vec<Entry>>>=const{RefCell::new(None)};}

async fn search_index() -> Result<Vec<Entry>, JsValue> {
    if let Some(index) = INDEX.with(|s| s.borrow().clone()) {
        return Ok(index);
    }
    let res: Response = JsFuture::from(window().fetch_with_str("/search-index.json"))
        .await?
        .dyn_into()?;
    if !res.ok() {
        return Err(JsValue::from_str("Search index could not load."));
    }
    let raw = JsFuture::from(res.json()?).await?;
    if !js_sys::Array::is_array(&raw) {
        return Err(JsValue::from_str("Search index was invalid."));
    }
    let entries = js_sys::Array::from(&raw)
        .iter()
        .filter_map(|v| {
            let url = string(&v, "url");
            // Only root-relative internal routes supplied by the static Rust index.
            if !url.starts_with('/') || url.starts_with("//") || url.contains('\\') {
                return None;
            }
            Some(Entry {
                url,
                title: string(&v, "title"),
                summary: string(&v, "summary"),
                category: string(&v, "category"),
                keywords: string(&v, "keywords"),
            })
        })
        .collect::<Vec<_>>();
    INDEX.with(|s| *s.borrow_mut() = Some(entries.clone()));
    Ok(entries)
}
fn render_search_status(
    results: &Element,
    title: &str,
    detail: &str,
    button_label: Option<&str>,
    clear_query: bool,
) {
    let box_el = element("div", "search-item", "");
    append(&box_el, &element("div", "search-item-title", title));
    append(&box_el, &element("p", "search-item-meta", detail));
    if let Some(label) = button_label {
        let btn = element("button", "search-item-meta", label);
        attr(&btn, "type", "button");
        event(&btn, "click", move |_| {
            if clear_query && let Some(el) = optional("searchInput") {
                let inp: HtmlInputElement = el.unchecked_into();
                inp.set_value("");
                let _ = inp.focus();
            }
            search();
        });
        append(&box_el, &btn);
    }
    append(results, &box_el);
}
static SEARCH_SEQ: AtomicU64 = AtomicU64::new(0);

fn render_search_view(results: &Element, view: SearchView, entries_owned: &[Entry], q: &str) {
    match view {
        SearchView::Idle => {
            render_search_status(
                results,
                "Start searching documentation",
                "Type a keyword to filter local docs pages. All search stays offline on this device.",
                None,
                false,
            );
        }
        SearchView::Loading => {
            render_search_status(
                results,
                "Searching...",
                "Checking the local documentation index.",
                None,
                false,
            );
        }
        SearchView::Empty => {
            render_search_status(
                results,
                "No matching pages found",
                &format!(
                    "No local docs matched \"{q}\". Try a shorter keyword or clear the search."
                ),
                Some("Clear search"),
                true,
            );
        }
        SearchView::Error => {
            render_search_status(
                results,
                "Search could not load",
                "The local search index failed to load. Check your connection or retry.",
                Some("Try again"),
                false,
            );
        }
        SearchView::Results(titles) => {
            for title in titles.into_iter().take(12) {
                if let Some(e) = entries_owned.iter().find(|item| item.title == title) {
                    let link = element("a", "search-item", "");
                    attr(&link, "href", &e.url);
                    append(&link, &element("div", "search-item-title", &e.title));
                    append(
                        &link,
                        &element(
                            "div",
                            "search-item-meta",
                            &format!("{} - {}", e.category, e.summary),
                        ),
                    );
                    append(results, &link);
                }
            }
        }
    }
}

fn search() {
    let seq = SEARCH_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let results = get("searchResults");
    let q = input("searchInput").value().trim().to_lowercase();
    clear(&results);
    if q.is_empty() {
        render_search_view(&results, SearchView::Idle, &[], &q);
        return;
    }
    render_search_view(&results, SearchView::Loading, &[], &q);
    spawn_local(async move {
        let result = search_index().await;
        let current_q = input("searchInput").value().trim().to_lowercase();
        let latest_seq = SEARCH_SEQ.load(Ordering::SeqCst);
        let (entries_owned, is_error) = match result {
            Ok(list) => (list, false),
            Err(_) => (Vec::new(), true),
        };
        let haystacks: Vec<String> = entries_owned
            .iter()
            .map(|item| format!("{} {}", item.summary, item.keywords))
            .collect();
        let refs: Vec<(&str, &str)> = entries_owned
            .iter()
            .zip(haystacks.iter())
            .map(|(item, h)| (item.title.as_str(), h.as_str()))
            .collect();
        let Some(view) = apply_search_result(seq, latest_seq, &q, &current_q, &refs, is_error)
        else {
            return;
        };
        let results = get("searchResults");
        clear(&results);
        render_search_view(&results, view, &entries_owned, &q);
    });
}
fn open_search() {
    if let Some(backdrop) = optional("searchBackdrop") {
        backdrop.set_hidden(false);
        let _ = input("searchInput").focus();
        search();
    }
}
fn close_search() {
    if let Some(backdrop) = optional("searchBackdrop") {
        backdrop.set_hidden(true);
        if let Some(btn) = optional("searchToggle") {
            let _ = btn.focus();
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
struct GalleryFilterDecision {
    visibility: Vec<bool>,
    visible: usize,
    total: usize,
    has_filter: bool,
    count_text: String,
    show_empty: bool,
}

fn eval_gallery_filter(
    query: &str,
    category: &str,
    cards: &[(&str, &str)],
) -> GalleryFilterDecision {
    let q = query.trim().to_lowercase();
    let mut visibility = Vec::with_capacity(cards.len());
    let mut visible = 0usize;
    for (search_text, card_cat) in cards {
        let matches_q = q.is_empty() || search_text.to_lowercase().contains(&q);
        let matches_cat = category == "all" || *card_cat == category;
        let show = matches_q && matches_cat;
        if show {
            visible += 1;
        }
        visibility.push(show);
    }
    let total = cards.len();
    let has_filter = !q.is_empty() || category != "all";
    let label = if total == 1 { "example" } else { "examples" };
    let count_text = format!("Showing {visible} of {total} {label}");
    GalleryFilterDecision {
        visibility,
        visible,
        total,
        has_filter,
        count_text,
        show_empty: visible == 0,
    }
}

fn gallery_filter() {
    let q = optional("exampleSearch")
        .map(|v| v.unchecked_into::<HtmlInputElement>().value())
        .unwrap_or_default();
    let cat = optional("exampleCategory")
        .map(|v| v.unchecked_into::<HtmlSelectElement>().value())
        .unwrap_or_else(|| "all".into());
    let cards = all("[data-example-card]");
    let meta: Vec<(String, String)> = cards
        .iter()
        .map(|c| {
            (
                c.get_attribute("data-search-text").unwrap_or_default(),
                c.get_attribute("data-category").unwrap_or_default(),
            )
        })
        .collect();
    let refs: Vec<(&str, &str)> = meta.iter().map(|(s, c)| (s.as_str(), c.as_str())).collect();
    let decision = eval_gallery_filter(&q, &cat, &refs);
    for (card, show) in cards.into_iter().zip(decision.visibility) {
        card.unchecked_into::<HtmlElement>().set_hidden(!show);
    }
    if let Some(count) = optional("exampleMatchCount") {
        count.set_text_content(Some(&decision.count_text));
    }
    if let Some(clear_btn) = optional("clearGalleryFilters") {
        clear_btn.set_hidden(!decision.has_filter);
    }
    if let Some(empty) = optional("exampleNoMatches") {
        empty.set_hidden(!decision.show_empty);
    }
}
fn reset_gallery_filters() {
    if let Some(i) = optional("exampleSearch") {
        let inp = i.unchecked_into::<HtmlInputElement>();
        inp.set_value("");
        let _ = inp.focus();
    }
    if let Some(sel) = optional("exampleCategory") {
        sel.unchecked_into::<HtmlSelectElement>().set_value("all");
    }
    gallery_filter();
}
pub fn start() {
    init_theme("themeToggle", "vilok-site-theme");
    if let (Some(btn), Some(nav)) = (optional("menuToggle"), optional("navLinks")) {
        let menu = btn.clone();
        event(&btn, "click", move |_| {
            let open = nav.class_list().toggle("open").unwrap_or(false);
            attr(&menu, "aria-expanded", &open.to_string());
        });
    }
    event(&document(), "click", |e| {
        if let Some(btn) = closest(&e, "[data-copy]") {
            let val = btn
                .get_attribute("data-copy-text")
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    btn.closest(".code-block")
                        .ok()
                        .flatten()?
                        .query_selector("code")
                        .ok()
                        .flatten()?
                        .text_content()
                })
                .unwrap_or_default();
            let before = btn.text_content().unwrap_or_default();
            copy(val, move |ok| {
                if ok {
                    temporarily(btn, "Copied!", before);
                } else {
                    btn.set_text_content(Some("Copy manually"));
                }
            });
        } else if let Some(btn) = closest(&e, "[data-download-code]") {
            let name = btn
                .get_attribute("data-filename")
                .unwrap_or_else(|| "program.vilok".into());
            let val = btn
                .get_attribute("data-download-code")
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    btn.closest(".card")
                        .ok()
                        .flatten()?
                        .query_selector("code")
                        .ok()
                        .flatten()?
                        .text_content()
                })
                .unwrap_or_default();
            download(&name, &val);
        }
    });
    if let Some(btn) = optional("searchToggle") {
        event(&btn, "click", |_| open_search());
    }
    if let Some(btn) = optional("searchClose") {
        event(&btn, "click", |_| close_search());
    }
    if let Some(b) = optional("searchBackdrop") {
        let el = b.clone();
        event(&b, "click", move |e| {
            if e.target()
                .is_some_and(|t| t == *el.unchecked_ref::<EventTarget>())
            {
                close_search();
            }
        });
    }
    if let Some(i) = optional("searchInput") {
        event(&i, "input", |_| search());
    }
    event(&document(), "keydown", |e| {
        let k: KeyboardEvent = e.unchecked_into();
        let search_open = optional("searchBackdrop").is_some_and(|x| !x.hidden());
        if (k.ctrl_key() || k.meta_key()) && k.key().eq_ignore_ascii_case("k") {
            k.prevent_default();
            open_search();
        } else if search_open && k.key() == "Escape" {
            k.prevent_default();
            close_search();
        } else if search_open
            && (k.key() == "Tab" || k.key() == "ArrowDown" || k.key() == "ArrowUp")
        {
            let mut focusables: Vec<HtmlElement> = Vec::new();
            if let Some(el) = optional("searchInput") {
                focusables.push(el.unchecked_into());
            }
            if let Some(el) = optional("searchClose") {
                focusables.push(el.unchecked_into());
            }
            if let Ok(list) = document().query_selector_all(
                "#searchResults a.search-item, #searchResults button:not([disabled]):not([hidden])",
            ) {
                for idx in 0..list.length() {
                    if let Some(node) = list.item(idx) {
                        focusables.push(node.unchecked_into());
                    }
                }
            }
            if !focusables.is_empty() {
                let active = document().active_element();
                let current = active
                    .as_ref()
                    .and_then(|a| focusables.iter().position(|f| f.is_same_node(Some(a))));
                let back = k.key() == "ArrowUp" || (k.key() == "Tab" && k.shift_key());
                let next = match current {
                    Some(i) if back => (i + focusables.len() - 1) % focusables.len(),
                    Some(i) => (i + 1) % focusables.len(),
                    None if back => focusables.len() - 1,
                    None => 0,
                };
                k.prevent_default();
                let _ = focusables[next].focus();
            }
        }
    });
    if let Some(i) = optional("exampleSearch") {
        event(&i, "input", |_| gallery_filter());
    }
    if let Some(i) = optional("exampleCategory") {
        event(&i, "change", |_| gallery_filter());
    }
    if let Some(btn) = optional("clearGalleryFilters") {
        event(&btn, "click", |_| reset_gallery_filters());
    }
    if let Some(btn) = optional("resetGalleryFiltersEmpty") {
        event(&btn, "click", |_| reset_gallery_filters());
    }
    if optional("exampleSearch").is_some() || optional("exampleCategory").is_some() {
        gallery_filter();
    }
    if let Some(frame) = all(".playground-frame").into_iter().next() {
        let frame: HtmlIFrameElement = frame.unchecked_into();
        let base = frame
            .get_attribute("data-src")
            .unwrap_or_else(|| "/playground-app/index.html".into());
        let query = params();
        let forward = UrlSearchParams::new().expect("URL query");
        if let Some(ex) = query.get("example").filter(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        }) {
            forward.set("example", &ex);
        }
        if let Some(lesson) = query
            .get("lesson")
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        {
            forward.set("lesson", &lesson);
        }
        let qs = forward.to_string().as_string().unwrap_or_default();
        frame.set_src(&if qs.is_empty() {
            base
        } else {
            format!("{base}?{qs}")
        });
    }
    if let Some(hint) = optional("detectedOs") {
        let ua = window()
            .navigator()
            .user_agent()
            .unwrap_or_default()
            .to_lowercase();
        let label = if ua.contains("win") {
            "Windows"
        } else if ua.contains("mac") {
            "macOS"
        } else if ua.contains("linux") {
            "Linux"
        } else {
            "your operating system"
        };
        hint.set_text_content(Some(&format!(
            "Detected locally: {label}. You can choose any platform below."
        )));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SearchView {
    Idle,
    Loading,
    Results(Vec<String>),
    Empty,
    Error,
}

fn apply_search_result(
    request_seq: u64,
    latest_seq: u64,
    request_query: &str,
    current_query: &str,
    entries: &[(&str, &str)],
    is_error: bool,
) -> Option<SearchView> {
    if request_seq != latest_seq || request_query != current_query {
        return None;
    }
    let q = request_query.trim().to_lowercase();
    if q.is_empty() {
        return Some(SearchView::Idle);
    }
    if is_error {
        return Some(SearchView::Error);
    }
    let hits: Vec<String> = entries
        .iter()
        .filter(|(title, summary)| format!("{title} {summary}").to_lowercase().contains(&q))
        .map(|(title, _)| (*title).to_string())
        .collect();
    if hits.is_empty() {
        Some(SearchView::Empty)
    } else {
        Some(SearchView::Results(hits))
    }
}

#[cfg(test)]
mod search_state_tests {
    use super::{SearchView, apply_search_result};

    #[test]
    fn handles_results_empty_clear_retry_and_stale_responses() {
        let index = [("Loops", "repeat and while"), ("Lists", "add and remove")];

        // Successful match
        assert_eq!(
            apply_search_result(1, 1, "loop", "loop", &index, false),
            Some(SearchView::Results(vec!["Loops".to_string()]))
        );

        // Zero matches
        assert_eq!(
            apply_search_result(2, 2, "zzzz", "zzzz", &index, false),
            Some(SearchView::Empty)
        );

        // Stale response after newer query is ignored
        assert_eq!(
            apply_search_result(1, 2, "loop", "list", &index, false),
            None
        );

        // Stale response after clearing to idle is ignored
        assert_eq!(apply_search_result(2, 3, "zzzz", "", &index, false), None);

        // Error then retry succeeds
        assert_eq!(
            apply_search_result(4, 4, "list", "list", &index, true),
            Some(SearchView::Error)
        );
        assert_eq!(
            apply_search_result(5, 5, "list", "list", &index, false),
            Some(SearchView::Results(vec!["Lists".to_string()]))
        );
        assert_eq!(SearchView::Loading, SearchView::Loading);
    }
}

#[cfg(test)]
mod gallery_filter_tests {
    use super::eval_gallery_filter;

    #[test]
    fn filters_count_combined_and_zero_matches() {
        let cards = [
            ("hello world basics", "basics"),
            ("table sort data", "data"),
            ("decimal math", "data"),
        ];
        let all = eval_gallery_filter("", "all", &cards);
        assert_eq!(all.visible, 3);
        assert!(!all.has_filter);
        assert!(!all.show_empty);
        assert_eq!(all.count_text, "Showing 3 of 3 examples");

        let combined = eval_gallery_filter("sort", "data", &cards);
        assert_eq!(combined.visibility, vec![false, true, false]);
        assert_eq!(combined.visible, 1);
        assert!(combined.has_filter);
        assert_eq!(combined.count_text, "Showing 1 of 3 examples");

        let none = eval_gallery_filter("nope", "basics", &cards);
        assert_eq!(none.visible, 0);
        assert!(none.show_empty);
    }
}
