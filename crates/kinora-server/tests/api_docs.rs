//! `docs/SERVER_API.md` must list every route `router()` registers.
//!
//! The router is read as source (`include_str!`), because an `axum::Router`
//! cannot be asked which routes it has. A route added to the router without a
//! row in the document's route table fails this test, and so does a row for a
//! route the router no longer has.

use std::collections::BTreeSet;

const ROUTER_SOURCE: &str = include_str!("../src/lib.rs");
const API_DOC: &str = include_str!("../../../docs/SERVER_API.md");

const ROUTES_START: &str = "<!-- routes:start -->";
const ROUTES_END: &str = "<!-- routes:end -->";

/// The method constructors of `axum::routing` and the method each stands for.
const METHODS: &[(&str, &str)] = &[
    ("get", "GET"),
    ("post", "POST"),
    ("put", "PUT"),
    ("delete", "DELETE"),
    ("patch", "PATCH"),
    ("head", "HEAD"),
    ("options", "OPTIONS"),
    ("trace", "TRACE"),
    ("connect", "CONNECT"),
    ("any", "ANY"),
];

/// One documented `METHOD /path` pair.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Route {
    method: String,
    path: String,
}

impl Route {
    fn new(method: &str, path: &str) -> Self {
        Self {
            method: method.to_string(),
            path: path.to_string(),
        }
    }

    fn label(&self) -> String {
        format!("{} {}", self.method, self.path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token<'a> {
    Ident(&'a str),
    Str(&'a str),
    Punct(char),
}

/// Split Rust source into the tokens the router is written from, dropping
/// comments, whitespace, numbers and character literals. Comments and strings
/// are skipped first, so a `.route(` inside either is not a route.
fn tokenize(source: &str) -> Vec<Token<'_>> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                // Rust block comments nest; the depth cannot exceed the
                // input, so a saturating count stays bounded.
                let mut depth = 1u32;
                while i < bytes.len() && depth > 0 {
                    if bytes[i..].starts_with(b"/*") {
                        depth = depth.saturating_add(1);
                        i += 2;
                    } else if bytes[i..].starts_with(b"*/") {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            b'"' => {
                let start = i + 1;
                i = start;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                // Malformed input (no closing quote) still ends the token,
                // so the scan always moves forward.
                tokens.push(Token::Str(&source[start..i.min(bytes.len())]));
                i = i.saturating_add(1).min(bytes.len());
            }
            b'\'' => {
                // A char literal may hold a parenthesis; a lifetime may not.
                if let Some(end) = char_literal_end(bytes, i) {
                    i = end;
                } else {
                    tokens.push(Token::Punct('\''));
                    i += 1;
                }
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                tokens.push(Token::Ident(&source[start..i]));
            }
            b if b.is_ascii_punctuation() => {
                tokens.push(Token::Punct(b as char));
                i += 1;
            }
            _ => i += 1,
        }
    }
    tokens
}

/// Where the character literal that starts at `i` ends, when it is one.
fn char_literal_end(bytes: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    if j >= bytes.len() {
        return None;
    }
    if bytes[j] == b'\\' {
        j += 2;
    } else {
        // One UTF-8 scalar: step over its continuation bytes.
        let mut len = 1;
        while j + len < bytes.len() && bytes[j + len] & 0b1100_0000 == 0b1000_0000 {
            len += 1;
        }
        j += len;
    }
    (j < bytes.len() && bytes[j] == b'\'').then_some(j + 1)
}

/// Every `METHOD /path` pair the router registers with `.route(path, ...)`.
///
/// A route whose path is not a string literal is reported under that name,
/// so the test asks for a document row instead of silently skipping it.
fn routes_in_router(source: &str) -> Vec<Route> {
    let tokens = tokenize(source);
    let mut routes = Vec::new();
    for i in 0..tokens.len() {
        let is_route = matches!(tokens.get(i), Some(Token::Punct('.')))
            && matches!(tokens.get(i + 1), Some(Token::Ident("route")))
            && matches!(tokens.get(i + 2), Some(Token::Punct('(')));
        if !is_route {
            continue;
        }
        let path = match tokens.get(i + 3) {
            Some(Token::Str(path)) => *path,
            _ => "<not a string literal>",
        };
        let mut depth = 1usize;
        let mut j = i + 3;
        while j < tokens.len() {
            match tokens[j] {
                Token::Punct('(') => depth = depth.saturating_add(1),
                Token::Punct(')') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                Token::Ident(name) => {
                    if matches!(tokens.get(j + 1), Some(Token::Punct('(')))
                        && let Some((_, method)) = METHODS.iter().find(|(n, _)| *n == name)
                    {
                        routes.push(Route::new(method, path));
                    }
                }
                _ => {}
            }
            j += 1;
        }
    }
    routes.sort();
    routes
}

/// The rows of the route table between the markers in the document.
fn routes_in_doc(doc: &str) -> Vec<Route> {
    let (_, after) = doc
        .split_once(ROUTES_START)
        .unwrap_or_else(|| panic!("{ROUTES_START} is missing from docs/SERVER_API.md"));
    let (table, _) = after
        .split_once(ROUTES_END)
        .unwrap_or_else(|| panic!("{ROUTES_END} is missing from docs/SERVER_API.md"));
    let mut routes = Vec::new();
    for line in table.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() < 3 {
            continue;
        }
        let method = cells[1].trim_matches('`');
        let path = cells[2].trim_matches('`');
        if METHODS.iter().any(|(_, m)| *m == method) && path.starts_with('/') {
            routes.push(Route::new(method, path));
        }
    }
    routes.sort();
    routes
}

#[test]
fn every_route_in_the_router_is_in_the_document() {
    let router: BTreeSet<Route> = routes_in_router(ROUTER_SOURCE).into_iter().collect();
    let doc: BTreeSet<Route> = routes_in_doc(API_DOC).into_iter().collect();
    assert!(!router.is_empty(), "no route was read from the router");
    assert!(!doc.is_empty(), "no route was read from the document");

    let missing: Vec<String> = router.difference(&doc).map(Route::label).collect();
    assert!(
        missing.is_empty(),
        "docs/SERVER_API.md has no row for: {}",
        missing.join(", ")
    );
}

#[test]
fn the_document_lists_no_route_the_router_does_not() {
    let router: BTreeSet<Route> = routes_in_router(ROUTER_SOURCE).into_iter().collect();
    let doc: BTreeSet<Route> = routes_in_doc(API_DOC).into_iter().collect();

    let stale: Vec<String> = doc.difference(&router).map(Route::label).collect();
    assert!(
        stale.is_empty(),
        "the router has no such route any more: {}",
        stale.join(", ")
    );
}

#[test]
fn only_real_route_calls_are_read() {
    let source = r#"
        // .route("/commented-out", get(nope))
        /* .route("/blocked", post(nope)) */
        const TEXT: &str = ".route(\"/in-a-string\", get(nope))";
        fn a() {}
        fn b() {}
        Router::new()
            .route("/plain", get(a).post(b))
            .route("/nested/{id}", delete(b))
            .fallback(not_found)
    "#;
    assert_eq!(
        routes_in_router(source),
        vec![
            Route::new("DELETE", "/nested/{id}"),
            Route::new("GET", "/plain"),
            Route::new("POST", "/plain"),
        ]
    );
}

#[test]
fn a_route_without_a_literal_path_is_not_skipped() {
    let source = r#"Router::new().route(SOME_PATH, get(a))"#;
    assert_eq!(
        routes_in_router(source),
        vec![Route::new("GET", "<not a string literal>")]
    );
}

#[test]
fn the_document_table_is_read_between_its_markers() {
    let doc = "\
<!-- routes:start -->
| Method | Path | Sign-in |
| --- | --- | --- |
| `GET` | `/api/health` | no |
| `POST` | `/api/items/query` | yes |
<!-- routes:end -->
| `DELETE` | `/api/old` | yes |
";
    assert_eq!(
        routes_in_doc(doc),
        vec![
            Route::new("GET", "/api/health"),
            Route::new("POST", "/api/items/query"),
        ]
    );
}
