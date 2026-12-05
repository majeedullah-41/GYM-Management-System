use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct CustomCoveragePreview {
    pub member_id: String,
    pub membership_plan_id: String,
    pub plan_name: String,
    pub agreed_fee: i64,
    pub billing_cycle_days: i64,
    pub from_date: String,
    pub to_date: String,
    pub days: i64,
    pub amount: i64,
    pub next_start_date: String,
    pub overlaps: bool,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateCustomPaymentRequest {
    pub member_id: String,
    pub membership_plan_id: String,
    pub from_date: String,
    pub to_date: String,
    pub payment_method: String,
    #[serde(default)]
    pub payment_date: Option<String>,
    #[serde(default)]
    pub payment_month: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub expected_amount: Option<i64>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}
