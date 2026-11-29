use axum::response::{Html, IntoResponse};

const INDEX_HTML: &str = include_str!("../ui/index.html");

/// Serves the embedded Admin Web Dashboard (`/ui`).
pub async fn index() -> impl IntoResponse {
    Html(INDEX_HTML)
}
