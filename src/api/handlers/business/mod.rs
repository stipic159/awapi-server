pub mod catalog_orders;
pub mod profile_replies;

pub use catalog_orders::*;
pub use profile_replies::*;

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post, put, patch, delete};
    axum::Router::new()
        .route("/business/catalog", get(get_catalog))
        .route("/business/collections", get(get_collections))
        .route("/business/orders/{order_id}", get(get_order))
        .route("/business/profile", patch(update_business_profile))
        .route("/business/profile/cover", put(set_cover_photo))
        .route( "/business/profile/cover/{id}", delete(remove_cover_photo), )
        .route("/business/quick-replies", put(set_quick_reply))
        .route( "/business/quick-replies/{id}", delete(delete_quick_reply), )
        .route("/business/send/product", post(send_product))
        .route("/business/send/catalog", post(send_catalog))
}
