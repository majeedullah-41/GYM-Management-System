use tauri::State;

use crate::database::Database;
use crate::dto::custom_payment::{CreateCustomPaymentRequest, CustomCoveragePreview};
use crate::dto::payment::PaymentResponse;
use crate::errors::AppError;
use crate::services::custom_payment_service;

use super::db::run_db;

#[tauri::command]
pub async fn preview_custom_payment(
    state: State<'_, Database>,
    member_id: String,
    from_date: String,
    to_date: String,
) -> Result<CustomCoveragePreview, AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        custom_payment_service::preview(c, &member_id, &from_date, &to_date)
    })
    .await
}

#[tauri::command]
pub async fn create_custom_payment(
    state: State<'_, Database>,
    request: CreateCustomPaymentRequest,
) -> Result<PaymentResponse, AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| custom_payment_service::create(c, request)).await
}
