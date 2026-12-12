use serde::{Deserialize, Serialize};

use crate::dto::billing::{MonthlyBillResponse, PaymentAllocationResponse};
use crate::models::Payment;

#[derive(Debug, Deserialize)]
pub struct PaymentDiscountRequest {
    pub monthly_bill_id: String,
    pub amount: i64,
}

#[derive(Debug, Deserialize)]
pub struct CreatePaymentRequest {
    pub member_id: String,
    pub membership_plan_id: String,
    pub amount: i64,
    pub payment_method: String,
    pub payment_date: String,
    pub payment_month: Option<String>,
    pub description: Option<String>,
    pub reference: Option<String>,
    pub notes: Option<String>,
    pub idempotency_key: Option<String>,
    pub discounts: Option<Vec<PaymentDiscountRequest>>,
    pub bill_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct UpdatePaymentRequest {
    pub description: Option<String>,
    pub reference: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct VoidPaymentRequest {
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaymentResponse {
    pub id: String,
    pub receipt_number: String,
    pub member_id: String,
    pub member_name: Option<String>,
    pub member_number: Option<String>,
    pub amount: i64,
    pub discount_amount: i64,
    pub payment_method: String,
    pub payment_date: String,
    pub membership_plan_id: String,
    pub membership_plan_name: Option<String>,
    pub membership_start_date: String,
    pub membership_expiry_date: String,
    pub payment_month: Option<String>,
    pub description: Option<String>,
    pub reference: Option<String>,
    pub notes: Option<String>,
    pub is_voided: bool,
    pub voided_at: Option<String>,
    pub void_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub allocations: Vec<PaymentAllocationResponse>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaymentSummary {
    pub plan_price: i64,
    pub billing_cycle_days: i32,
    /// Back-due: the accumulated shortfall across the member's lapsed/current
    /// cycles for this plan (periods whose shortfall has not yet been settled).
    pub back_due: i64,
    /// The price of a brand-new period that will be opened by this payment
    /// (0 when an active period is being extended/reused).
    pub new_period_due: i64,
    pub previously_paid: i64,
    pub outstanding: i64,
    pub is_first_payment: bool,
    pub membership_start_date: Option<String>,
    pub membership_expiry_date: Option<String>,
    pub previous_dues: i64,
    pub current_month_fee: i64,
    pub paid_through: Option<String>,
    pub coverage_end: Option<String>,
    pub last_payment_date: Option<String>,
    pub days_since_last_payment: Option<i64>,
    pub days_left: Option<i64>,
    pub billing_timing: String,
    pub bills: Vec<MonthlyBillResponse>,
}

impl PaymentResponse {
    pub fn from_payment(
        payment: Payment,
        member_name: Option<String>,
        member_number: Option<String>,
        plan_name: Option<String>,
    ) -> Self {
        use crate::utils::formatting::capitalize_name;
        Self {
            id: payment.id,
            receipt_number: payment.receipt_number,
            member_id: payment.member_id,
            member_name: member_name.map(|v| capitalize_name(&v)),
            member_number,
            amount: payment.amount,
            discount_amount: payment.discount_amount,
            payment_method: payment.payment_method,
            payment_date: payment.payment_date,
            membership_plan_id: payment.membership_plan_id,
            membership_plan_name: plan_name.map(|v| capitalize_name(&v)),
            membership_start_date: payment.membership_start_date.clone(),
            membership_expiry_date: payment.membership_expiry_date.clone(),
            payment_month: payment.payment_month.clone(),
            description: payment.description.clone(),
            reference: payment.reference,
            notes: payment.notes,
            is_voided: payment.is_voided,
            voided_at: payment.voided_at,
            void_reason: payment.void_reason,
            created_at: payment.created_at,
            updated_at: payment.updated_at,
            allocations: Vec::new(),
        }
    }
}
