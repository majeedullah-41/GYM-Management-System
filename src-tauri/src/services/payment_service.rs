use chrono::{Duration, NaiveDate};
use rusqlite::Connection;

use crate::dto::payment::{
    CreatePaymentRequest, PaymentResponse, PaymentSummary, UpdatePaymentRequest,
};
use crate::errors::AppError;
use crate::models::{Payment, Receipt};
use crate::repositories::{
    member_repository, membership_plan_repository, payment_repository, receipt_repository,
};
use crate::utils::constants::{is_valid_payment_method, PAYMENT_METHODS};
use crate::utils::dates::now_iso8601;

fn determine_enrollment_start_date(
    admission_date: Option<&str>,
    payment_date: &str,
    has_history: bool,
    has_payments: bool,
) -> String {
    if !has_history && !has_payments {
        if let Some(adm) = admission_date {
            if let (Ok(adm_d), Ok(pay_d)) = (
                crate::utils::dates::parse_date(adm),
                crate::utils::dates::parse_date(payment_date),
            ) {
                if adm_d <= pay_d {
                    return adm_d.format("%Y-%m-%d").to_string();
                }
            }
        }
    }
    crate::utils::dates::parse_date(payment_date)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| payment_date.to_string())
}

pub fn create_payment(
    conn: &Connection,
    request: CreatePaymentRequest,
) -> Result<PaymentResponse, AppError> {
    if request.amount < 0 {
        return Err(AppError::ValidationError(
            "Payment amount cannot be negative".into(),
        ));
    }

    if !is_valid_payment_method(&request.payment_method) {
        return Err(AppError::ValidationError(format!(
            "Invalid payment method '{}'. Must be one of: {}",
            request.payment_method,
            PAYMENT_METHODS.join(", ")
        )));
    }

    if let Some(ref key) = request.idempotency_key {
        if key.trim().is_empty() {
            return Err(AppError::ValidationError(
                "Invalid payment request key".into(),
            ));
        }
        if let Some(existing) = payment_repository::get_by_idempotency_key(conn, key)? {
            return resolve_payment_response(conn, existing);
        }
    }

    let member =
        member_repository::get_operational_by_id(conn, &request.member_id)?.ok_or_else(|| {
            AppError::NotFoundError(format!("Member '{}' not found", request.member_id))
        })?;
    if member.is_archived {
        return Err(AppError::ValidationError(
            "Cannot record payment for an archived member".into(),
        ));
    }

    let plan = membership_plan_repository::get_by_id(conn, &request.membership_plan_id)?
        .ok_or_else(|| {
            AppError::NotFoundError(format!(
                "Membership plan '{}' not found",
                request.membership_plan_id
            ))
        })?;

    if !plan.is_active {
        return Err(AppError::ValidationError(
            "Cannot record payment for an inactive plan".into(),
        ));
    }

    if NaiveDate::parse_from_str(&request.payment_date, "%Y-%m-%d").is_err() {
        return Err(AppError::ValidationError(
            "Invalid payment date format. Use YYYY-MM-DD".into(),
        ));
    }

    let tx = conn.unchecked_transaction()?;
    let membership = match crate::repositories::billing_repository::get_open_membership(
        &tx,
        &request.member_id,
    )? {
        Some(mut m) if m.membership_plan_id == request.membership_plan_id => {
            if let Some(ref adm) = member.admission_date {
                let today_str = crate::utils::dates::today_iso();
                if let (Ok(adm_d), Ok(bstart_d), Ok(today_d)) = (
                    crate::utils::dates::parse_date(adm),
                    crate::utils::dates::parse_date(&m.billing_start_date),
                    crate::utils::dates::parse_date(&today_str),
                ) {
                    if adm_d < bstart_d && adm_d <= today_d {
                        let other_memberships: i64 = tx.query_row(
                            "SELECT COUNT(*) FROM memberships WHERE member_id = ?1 AND id != ?2",
                            rusqlite::params![&request.member_id, &m.id],
                            |r| r.get(0),
                        )?;
                        let has_payments = member_repository::has_any_payments(&tx, &request.member_id)?;
                        if other_memberships == 0 && !has_payments {
                            let normalized_adm = adm_d.format("%Y-%m-%d").to_string();
                            crate::services::billing_service::adjust_membership_start_date(
                                &tx,
                                &m.id,
                                &normalized_adm,
                            )?;
                            m.enrollment_date = normalized_adm.clone();
                            m.billing_start_date = normalized_adm;
                        }
                    }
                }
            }
            m
        }
        Some(_) => {
            return Err(AppError::ValidationError(
                "Selected plan does not match the member's active membership".into(),
            ))
        }
        None => {
            let has_history = crate::repositories::billing_repository::has_membership_history(
                &tx,
                &request.member_id,
            )?;
            let has_payments = member_repository::has_any_payments(&tx, &request.member_id)?;
            let start_date = determine_enrollment_start_date(
                member.admission_date.as_deref(),
                &request.payment_date,
                has_history,
                has_payments,
            );
            crate::services::billing_service::create_membership_for_plan(
                &tx,
                &request.member_id,
                &request.membership_plan_id,
                &start_date,
                None,
            )?
        }
    };
    crate::services::billing_service::ensure_monthly_billing_generated(&tx, &request.member_id)?;
    let mut targets =
        crate::repositories::billing_repository::list_outstanding_bills(&tx, &request.member_id)?;
    if let Some(ref selected_ids) = request.bill_ids {
        if selected_ids.is_empty() {
            return Err(AppError::ValidationError(
                "Please select at least one billing period to pay".into(),
            ));
        }
        for bid in selected_ids {
            if !targets
                .iter()
                .any(|b| &b.id == bid || format!("period:{}", b.billing_period) == *bid)
            {
                return Err(AppError::ValidationError(format!(
                    "Bill '{}' is not an outstanding bill for this member",
                    bid
                )));
            }
        }
        targets.retain(|b| {
            selected_ids.contains(&b.id)
                || selected_ids.contains(&format!("period:{}", b.billing_period))
        });
    }
    let discounts = request.discounts.unwrap_or_default();
    let mut resolved_discounts: Vec<(&crate::models::MonthlyBill, i64)> = Vec::new();
    for d in &discounts {
        let bill = targets
            .iter()
            .find(|b| b.id == d.monthly_bill_id || format!("period:{}", b.billing_period) == d.monthly_bill_id)
            .ok_or_else(|| {
                AppError::ValidationError(format!(
                    "Discount period '{}' is not outstanding for this member",
                    d.monthly_bill_id
                ))
            })?;
        resolved_discounts.push((bill, d.amount));
    }
    let total_discount: i64 = resolved_discounts.iter().map(|(_, a)| *a).sum();
    if request.amount == 0 && total_discount == 0 {
        return Err(AppError::ValidationError(
            "A payment without any amount must grant a discount".into(),
        ));
    }
    let mut seen_bill_ids: Vec<&str> = Vec::new();
    for (bill, amount) in &resolved_discounts {
        if seen_bill_ids.contains(&bill.id.as_str()) {
            return Err(AppError::ValidationError(
                "Each period can have at most one discount per payment".into(),
            ));
        }
        seen_bill_ids.push(bill.id.as_str());
        if *amount < 0 {
            return Err(AppError::ValidationError(
                "Discount amounts cannot be negative".into(),
            ));
        }
        if *amount > bill.expected_amount - bill.paid_amount - bill.discount_amount {
            return Err(AppError::ValidationError(
                "Discount exceeds the outstanding amount for a period".into(),
            ));
        }
    }
    let effective_targets: Vec<crate::models::MonthlyBill> = targets
        .iter()
        .map(|b| {
            let mut nb = b.clone();
            nb.discount_amount = b.discount_amount
                + resolved_discounts
                    .iter()
                    .find(|(bill, _)| bill.id == b.id)
                    .map(|(_, a)| *a)
                    .unwrap_or(0);
            nb
        })
        .collect();
    let ledger_due: i64 = effective_targets
        .iter()
        .map(|b| (b.expected_amount - b.paid_amount - b.discount_amount).max(0))
        .sum();
    let max_allowed = ledger_due;
    if request.amount > max_allowed {
        return Err(AppError::ValidationError(format!(
            "Payment amount Rs. {} exceeds total dues Rs. {}",
            request.amount, max_allowed
        )));
    }

    let membership_amount = request.amount;
    let now = now_iso8601();
    let receipt_number = payment_repository::next_receipt_number(&tx)?;
    let mut remaining = membership_amount;
    let mut covered_bills: Vec<&crate::models::MonthlyBill> = Vec::new();
    for bill in &effective_targets {
        let has_discount = resolved_discounts
            .iter()
            .any(|(target_bill, amt)| target_bill.id == bill.id && *amt > 0);
        let due = (bill.expected_amount - bill.paid_amount - bill.discount_amount).max(0);
        if remaining > 0 && due > 0 {
            let allocated = remaining.min(due);
            remaining -= allocated;
            covered_bills.push(bill);
        } else if has_discount {
            covered_bills.push(bill);
        }
    }
    let start_date = covered_bills
        .first()
        .map(|b| b.period_start.clone())
        .or_else(|| targets.first().map(|b| b.period_start.clone()))
        .unwrap_or_else(|| request.payment_date.clone());
    let expiry_date = covered_bills
        .last()
        .map(|b| b.period_end.clone())
        .or_else(|| targets.first().map(|b| b.period_end.clone()))
        .unwrap_or_else(|| request.payment_date.clone());

    let payment = Payment {
        id: uuid::Uuid::new_v4().to_string(),
        receipt_number: receipt_number.clone(),
        member_id: request.member_id.clone(),
        amount: request.amount,
        discount_amount: total_discount,
        payment_method: request.payment_method.clone(),
        payment_date: request.payment_date.clone(),
        membership_plan_id: request.membership_plan_id.clone(),
        membership_start_date: start_date.clone(),
        membership_expiry_date: expiry_date.clone(),
        payment_month: request.payment_month.clone(),
        description: request.description.clone(),
        reference: request.reference.clone(),
        notes: request.notes.clone(),
        is_voided: false,
        voided_at: None,
        void_reason: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };

    payment_repository::create(&tx, &payment)?;
    payment_repository::set_recurring_metadata(
        &tx,
        &payment.id,
        request.idempotency_key.as_deref(),
    )?;
    let today = crate::utils::dates::today_iso();
    for (bill, amount) in &resolved_discounts {
        if *amount <= 0 {
            continue;
        }
        let cumulative = bill.discount_amount + *amount;
        let status = crate::services::billing_service::bill_status(
            &bill.period_start,
            &bill.period_end,
            bill.paid_amount,
            cumulative,
            bill.expected_amount,
            &today,
        );
        crate::repositories::billing_repository::set_bill_discount(
            &tx, &bill.id, cumulative, status, &now,
        )?;
        crate::repositories::billing_repository::create_payment_discount(
            &tx, &payment.id, &bill.id, &request.member_id, *amount, &now,
        )?;
    }
    crate::services::billing_service::allocate_payment(
        &tx,
        &payment.id,
        &effective_targets,
        membership_amount,
        &now,
    )?;

    let receipt = Receipt {
        id: uuid::Uuid::new_v4().to_string(),
        receipt_number: receipt_number.clone(),
        payment_id: payment.id.clone(),
        issued_at: now.clone(),
        created_at: now,
    };
    receipt_repository::create(&tx, &receipt)?;
    tx.commit()?;

    log::info!(
        "Payment {} recorded: Rs. {} from {} ({})",
        receipt_number,
        payment.amount,
        member.full_name,
        member.member_number
    );

    let mut response = PaymentResponse::from_payment(
        payment,
        Some(member.full_name),
        Some(member.member_number),
        Some(plan.name),
    );
    response.allocations =
        crate::repositories::billing_repository::list_payment_allocations(conn, &response.id)?
            .into_iter()
            .map(|(billing_period, period_start, period_end, amount)| {
                crate::dto::billing::PaymentAllocationResponse {
                    billing_period,
                    period_start,
                    period_end,
                    amount,
                }
            })
            .collect();
    let _ = membership;
    Ok(response)
}

pub fn get_payment_summary(
    conn: &Connection,
    member_id: &str,
    plan_id: &str,
) -> Result<PaymentSummary, AppError> {
    let plan = membership_plan_repository::get_by_id(conn, plan_id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Plan '{}' not found", plan_id)))?;

    if !plan.is_active {
        return Err(AppError::ValidationError(
            "Cannot calculate summary for an inactive plan".into(),
        ));
    }

    let is_first_payment = !member_repository::has_any_payments(conn, member_id)?;

    let billing = crate::services::billing_service::get_billing_summary(conn, member_id)?;
    if let Some(active_plan) = &billing.membership_plan_id {
        if active_plan != plan_id {
            return Err(AppError::ValidationError(
                "Selected plan does not match the member's active membership".into(),
            ));
        }
    }
    let has_open_membership =
        crate::repositories::billing_repository::get_open_membership(conn, member_id)?.is_some();
    let today = crate::utils::dates::today_iso();
    let postpaid = crate::services::billing_service::is_postpaid(conn);
    let (back_due, current_month_fee, bills) = if !has_open_membership {
        let member = member_repository::get_operational_by_id(conn, member_id)?
            .ok_or_else(|| AppError::NotFoundError(format!("Member '{member_id}' not found")))?;
        let today_date = NaiveDate::parse_from_str(&today, "%Y-%m-%d").map_err(|_| {
            AppError::ValidationError(format!("Invalid date '{today}'"))
        })?;
        let has_history =
            crate::repositories::billing_repository::has_membership_history(conn, member_id)?;
        let has_payments = !is_first_payment;
        let start_date_str = determine_enrollment_start_date(
            member.admission_date.as_deref(),
            &today,
            has_history,
            has_payments,
        );
        let start_date = NaiveDate::parse_from_str(&start_date_str, "%Y-%m-%d").map_err(|_| {
            AppError::ValidationError(format!("Invalid date '{start_date_str}'"))
        })?;
        let cycle_days = i64::from(plan.duration_days);
        let mut cursor = start_date;
        let mut preview_bills = Vec::new();
        let mut past_dues = 0;
        let mut current_fee = 0;
        while cursor <= today_date {
            let following = cursor + Duration::days(cycle_days);
            let period_end = following - Duration::days(1);
            let is_current = if postpaid {
                today_date < period_end
            } else {
                today_date < following
            };
            let status = if is_current { "CURRENT" } else { "DUE" };
            let period_key = crate::services::billing_service::cycle_key(cursor);
            let bill = crate::dto::billing::MonthlyBillResponse {
                id: format!("period:{}", period_key),
                membership_id: String::new(),
                membership_plan_id: plan.id.clone(),
                billing_period: period_key,
                period_start: cursor.format("%Y-%m-%d").to_string(),
                period_end: period_end.format("%Y-%m-%d").to_string(),
                due_date: if postpaid {
                    period_end.format("%Y-%m-%d").to_string()
                } else {
                    cursor.format("%Y-%m-%d").to_string()
                },
                expected_amount: plan.price,
                paid_amount: 0,
                discount_amount: 0,
                remaining_amount: plan.price,
                status: status.to_string(),
                coverage_kind: "cycle".to_string(),
            };
            if is_current {
                current_fee += plan.price;
            } else {
                past_dues += plan.price;
            }
            preview_bills.push(bill);
            cursor = following;
        }
        (past_dues, current_fee, preview_bills)
    } else {
        (billing.previous_dues, billing.current_month_fee, billing.bills)
    };
    let new_period_due = current_month_fee;
    let previously_paid = bills
        .iter()
        .find(|b| b.period_start <= today && b.period_end >= today)
        .map(|b| b.paid_amount)
        .unwrap_or(0);
    let outstanding = if has_open_membership && postpaid {
        billing.total_outstanding
    } else if postpaid {
        back_due
    } else {
        back_due + current_month_fee
    };

    Ok(PaymentSummary {
        plan_price: if has_open_membership {
            billing.monthly_fee
        } else {
            plan.price
        },
        back_due,
        new_period_due,
        previously_paid,
        outstanding,
        is_first_payment,
        membership_start_date: if has_open_membership {
            billing.enrollment_date.clone()
        } else {
            bills.first().map(|b| b.period_start.clone())
        },
        membership_expiry_date: billing.paid_through.clone(),
        previous_dues: back_due,
        current_month_fee,
        paid_through: billing.paid_through.clone(),
        coverage_end: billing.coverage_end.clone(),
        last_payment_date: billing.last_payment_date.clone(),
        days_since_last_payment: billing.days_since_last_payment,
        days_left: billing.days_left,
        billing_timing: if postpaid {
            "postpaid".to_string()
        } else {
            "prepaid".to_string()
        },
        bills,
    })
}

pub fn get_payment(conn: &Connection, id: &str) -> Result<PaymentResponse, AppError> {
    let payment = payment_repository::get_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Payment '{}' not found", id)))?;
    resolve_payment_response(conn, payment)
}

#[allow(clippy::too_many_arguments)]
pub fn list_payments(
    conn: &Connection,
    search: &str,
    date_from: Option<&str>,
    date_to: Option<&str>,
    member_id: Option<&str>,
    plan_id: Option<&str>,
    status: Option<&str>,
) -> Result<Vec<PaymentResponse>, AppError> {
    let payments =
        payment_repository::list(conn, search, date_from, date_to, member_id, plan_id, status)?;
    payments
        .into_iter()
        .map(|p| resolve_payment_response(conn, p))
        .collect()
}

pub fn update_payment(
    conn: &Connection,
    id: &str,
    request: UpdatePaymentRequest,
) -> Result<PaymentResponse, AppError> {
    let payment = payment_repository::get_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Payment '{}' not found", id)))?;

    if payment.is_voided {
        return Err(AppError::ValidationError(
            "Cannot update a voided payment".into(),
        ));
    }

    let now = now_iso8601();
    payment_repository::update_fields(
        conn,
        id,
        request.description,
        request.reference,
        request.notes,
        &now,
    )?;

    let updated = payment_repository::get_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Payment '{}' not found", id)))?;
    resolve_payment_response(conn, updated)
}

pub fn list_member_payments(
    conn: &Connection,
    member_id: &str,
) -> Result<Vec<PaymentResponse>, AppError> {
    let payments = payment_repository::list_by_member(conn, member_id)?;
    payments
        .into_iter()
        .map(|p| resolve_payment_response(conn, p))
        .collect()
}

pub fn resolve_single(conn: &Connection, payment: Payment) -> Result<PaymentResponse, AppError> {
    resolve_payment_response(conn, payment)
}

pub fn void_payment(
    conn: &Connection,
    id: &str,
    reason: &str,
) -> Result<PaymentResponse, AppError> {
    let payment = payment_repository::get_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Payment '{}' not found", id)))?;

    if payment.is_voided {
        return Err(AppError::ValidationError(
            "Payment is already voided".into(),
        ));
    }

    if reason.trim().is_empty() {
        return Err(AppError::ValidationError("Void reason is required".into()));
    }

    let now = now_iso8601();
    let tx = conn.unchecked_transaction()?;
    let today = crate::utils::dates::today_iso();
    for (bill_id, paid, amount) in
        crate::repositories::billing_repository::list_payment_bill_allocations(&tx, id)?
    {
        let bill = crate::repositories::billing_repository::get_bill(&tx, &bill_id)?.ok_or_else(
            || AppError::NotFoundError(format!("Bill '{}' not found", bill_id)),
        )?;
        let new_paid = (paid - amount).max(0);
        let status = crate::services::billing_service::bill_status(
            &bill.period_start,
            &bill.period_end,
            new_paid,
            bill.discount_amount,
            bill.expected_amount,
            &today,
        );
        crate::repositories::billing_repository::set_bill_paid(
            &tx, &bill_id, new_paid, status, &now,
        )?;
    }
    for (bill_id, amount) in
        crate::repositories::billing_repository::list_payment_discounts(&tx, id)?
    {
        let bill = crate::repositories::billing_repository::get_bill(&tx, &bill_id)?.ok_or_else(
            || AppError::NotFoundError(format!("Bill '{}' not found", bill_id)),
        )?;
        let new_discount = (bill.discount_amount - amount).max(0);
        let status = crate::services::billing_service::bill_status(
            &bill.period_start,
            &bill.period_end,
            bill.paid_amount,
            new_discount,
            bill.expected_amount,
            &today,
        );
        crate::repositories::billing_repository::set_bill_discount(
            &tx, &bill_id, new_discount, status, &now,
        )?;
    }
    payment_repository::void_payment(&tx, id, reason.trim(), &now)?;
    payment_repository::delete_allocations_for_payment(&tx, id)?;
    crate::repositories::billing_repository::delete_payment_discounts_for_payment(&tx, id)?;
    tx.commit()?;

    log::info!("Voided payment {}: {}", payment.receipt_number, reason);

    let updated = payment_repository::get_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Payment '{}' not found", id)))?;
    resolve_payment_response(conn, updated)
}

fn resolve_payment_response(
    conn: &Connection,
    payment: Payment,
) -> Result<PaymentResponse, AppError> {
    let member_name = member_repository::get_by_id(conn, &payment.member_id)?.map(|m| m.full_name);
    let member_number =
        member_repository::get_by_id(conn, &payment.member_id)?.map(|m| m.member_number);
    let plan_name =
        membership_plan_repository::get_by_id(conn, &payment.membership_plan_id)?.map(|p| p.name);

    let payment_id = payment.id.clone();
    let mut response =
        PaymentResponse::from_payment(payment, member_name, member_number, plan_name);
    response.allocations =
        crate::repositories::billing_repository::list_payment_allocations(conn, &payment_id)?
            .into_iter()
            .map(|(billing_period, period_start, period_end, amount)| {
                crate::dto::billing::PaymentAllocationResponse {
                    billing_period,
                    period_start,
                    period_end,
                    amount,
                }
            })
            .collect();
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::migrations;
    use crate::dto::payment::PaymentDiscountRequest;
    use rusqlite::params;

    fn test_db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        migrations::run_migrations(&mut conn).unwrap();
        crate::repositories::settings_repository::save_billing_settings(
            &conn,
            &crate::repositories::settings_repository::BillingSettings {
                timing: "prepaid".into(),
            },
        )
        .unwrap();
        conn
    }

    fn insert_test_member(conn: &Connection, name: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_iso8601();
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 0, ?4, ?5)",
            params![id, "GYM-000001", name, now, now],
        )
        .unwrap();
        id
    }

    fn insert_test_member_with_fee(conn: &Connection, name: &str, fee: i64) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_iso8601();
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, admission_fee, is_archived, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
            params![id, "GYM-000001", name, fee, now, now],
        )
        .unwrap();
        id
    }

    fn insert_test_member_with_admission(
        conn: &Connection,
        name: &str,
        admission_date: &str,
    ) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_iso8601();
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, admission_date, is_archived, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
            params![id, "GYM-000001", name, admission_date, now, now],
        )
        .unwrap();
        id
    }

    fn insert_test_plan(
        conn: &Connection,
        name: &str,
        price: i64,
        days: i32,
        active: bool,
    ) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_iso8601();
        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, is_active, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, name, days, price, active as i32, now, now],
        )
        .unwrap();
        id
    }

    fn valid_request(member_id: &str, plan_id: &str, amount: i64) -> CreatePaymentRequest {
        CreatePaymentRequest {
            member_id: member_id.to_string(),
            membership_plan_id: plan_id.to_string(),
            amount,
            payment_method: "Cash".to_string(),
            payment_date: "2025-01-15".to_string(),
            payment_month: None, description: None,
            reference: None,
            notes: None,
            idempotency_key: None,
            discounts: None,
            bill_ids: None,
        }
    }

    #[test]
    fn should_preview_backfilled_dues_in_payment_summary_without_open_membership() {
        let conn = test_db();
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(90))
            .format("%Y-%m-%d")
            .to_string();
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        let member = crate::services::member_service::create_member(
            &conn,
            crate::dto::member::CreateMemberRequest {
                full_name: "Bilal".to_string(),
                father_name: None,
                phone: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                gender: None,
                blood_group: None,
                notes: None,
                admission_date: Some(admission.clone()),
                membership_plan_id: None,
                monthly_fee: None,
            },
        )
        .unwrap();

        let summary = get_payment_summary(&conn, &member.id, &plan_id).unwrap();
        assert_eq!(summary.back_due, 6000);
        assert_eq!(summary.current_month_fee, 2000);
        assert_eq!(summary.outstanding, 8000);
        assert_eq!(summary.bills.len(), 4);
        assert_eq!(
            summary.bills.iter().map(|b| b.status.as_str()).collect::<Vec<_>>(),
            vec!["DUE", "DUE", "DUE", "CURRENT"]
        );
    }

    #[test]
    fn should_create_payment_with_valid_data() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let result = create_payment(&conn, valid_request(&member_id, &plan_id, 2000)).unwrap();
        assert_eq!(result.amount, 2000);
        assert!(result.receipt_number.starts_with("RCP-"));
        assert_eq!(result.member_name.as_deref(), Some("Ahmad"));
        assert_eq!(result.membership_plan_name.as_deref(), Some("Monthly"));
        assert!(!result.membership_start_date.is_empty());
        assert!(!result.membership_expiry_date.is_empty());
    }

    #[test]
    fn should_backfill_dues_to_admission_date_for_first_plan() {
        let conn = test_db();
        let today = crate::utils::dates::today_iso();
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(90))
            .format("%Y-%m-%d")
            .to_string();
        let member_id = insert_test_member_with_admission(&conn, "Ahmad", &admission);
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let mut request = valid_request(&member_id, &plan_id, 2000);
        request.payment_date = today.clone();
        create_payment(&conn, request).unwrap();

        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &member_id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.enrollment_date, admission);

        let bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &member_id).unwrap();
        assert_eq!(bills.len(), 4);
        assert_eq!(bills[0].period_start, admission);
        assert_eq!(
            bills.iter().map(|b| b.status.as_str()).collect::<Vec<_>>(),
            vec!["PAID", "DUE", "DUE", "CURRENT"]
        );
    }

    #[test]
    fn should_not_backfill_to_admission_when_member_has_history() {
        let conn = test_db();
        let today = crate::utils::dates::today_iso();
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(60))
            .format("%Y-%m-%d")
            .to_string();
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        let member = crate::services::member_service::create_member(
            &conn,
            crate::dto::member::CreateMemberRequest {
                full_name: "Ahmad".to_string(),
                father_name: None,
                phone: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                gender: None,
                blood_group: None,
                notes: None,
                admission_date: Some(admission.clone()),
                membership_plan_id: Some(plan_id.clone()),
                monthly_fee: None,
            },
        )
        .unwrap();
        crate::services::billing_service::end_active_membership(
            &conn,
            &member.id,
            "cancelled",
            &today,
        )
        .unwrap();

        let mut request = valid_request(&member.id, &plan_id, 2000);
        request.payment_date = today.clone();
        create_payment(&conn, request).unwrap();

        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &member.id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.enrollment_date, today);
        assert_ne!(membership.enrollment_date, admission);
    }

    #[test]
    fn should_reject_zero_amount() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let result = create_payment(&conn, valid_request(&member_id, &plan_id, 0));
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_negative_amount() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let result = create_payment(&conn, valid_request(&member_id, &plan_id, -100));
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_invalid_member() {
        let conn = test_db();
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let result = create_payment(&conn, valid_request("nonexistent", &plan_id, 2000));
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_invalid_plan() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");

        let result = create_payment(&conn, valid_request(&member_id, "nonexistent", 2000));
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_inactive_plan() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, false);

        let result = create_payment(&conn, valid_request(&member_id, &plan_id, 2000));
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_invalid_payment_method() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let mut req = valid_request(&member_id, &plan_id, 2000);
        req.payment_method = "Crypto".to_string();
        let result = create_payment(&conn, req);
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_invalid_date_format() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let mut req = valid_request(&member_id, &plan_id, 2000);
        req.payment_date = "15-01-2025".to_string();
        let result = create_payment(&conn, req);
        assert!(result.is_err());
    }

    #[test]
    #[ignore = "superseded legacy multi-plan purchase workflow"]
    fn should_generate_correct_receipt_number() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan1 = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        let plan2 = insert_test_plan(&conn, "Quarterly", 5000, 90, true);

        let p1 = create_payment(&conn, valid_request(&member_id, &plan1, 2000)).unwrap();
        assert_eq!(p1.receipt_number, "RCP-000001");

        let p2 = create_payment(&conn, valid_request(&member_id, &plan2, 1000)).unwrap();
        assert_eq!(p2.receipt_number, "RCP-000002");
    }

    #[test]
    fn should_get_payment_with_resolved_names() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad Khan");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let created = create_payment(&conn, valid_request(&member_id, &plan_id, 2000)).unwrap();
        let fetched = get_payment(&conn, &created.id).unwrap();

        assert_eq!(fetched.member_name.as_deref(), Some("Ahmad Khan"));
        assert_eq!(fetched.membership_plan_name.as_deref(), Some("Monthly"));
    }

    #[test]
    fn should_list_payments_with_search() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let req = CreatePaymentRequest {
            member_id: member_id.clone(),
            membership_plan_id: plan_id.clone(),
            amount: 2000,
            payment_method: "Cash".to_string(),
            payment_date: "2025-01-15".to_string(),
            payment_month: None, description: None,
            reference: None,
            notes: None,
            idempotency_key: None,
            discounts: None,
            bill_ids: None,
        };
        let created = create_payment(&conn, req).unwrap();

        let results =
            list_payments(&conn, &created.receipt_number, None, None, None, None, None).unwrap();
        assert_eq!(results.len(), 1);
    }

    #[test]
    #[ignore = "superseded legacy multi-plan purchase workflow"]
    fn should_list_member_payments() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan1 = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        let plan2 = insert_test_plan(&conn, "Quarterly", 5000, 90, true);

        create_payment(&conn, valid_request(&member_id, &plan1, 2000)).unwrap();
        create_payment(&conn, valid_request(&member_id, &plan2, 500)).unwrap();

        let payments = list_member_payments(&conn, &member_id).unwrap();
        assert_eq!(payments.len(), 2);
    }

    #[test]
    #[ignore = "superseded repeated payment without an outstanding bill"]
    fn should_accept_all_valid_payment_methods() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");

        for method in PAYMENT_METHODS {
            let plan_id = insert_test_plan(&conn, &format!("Plan-{}", method), 2000, 30, true);
            let mut req = valid_request(&member_id, &plan_id, 2000);
            req.payment_method = method.to_string();
            let result = create_payment(&conn, req);
            assert!(result.is_ok(), "Method '{}' should be valid", method);
        }
    }

    #[test]
    fn should_reject_nonexistent_payment_lookup() {
        let conn = test_db();
        let result = get_payment(&conn, "nonexistent");
        assert!(result.is_err());
    }

    #[test]
    fn should_allow_partial_payment() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let result = create_payment(&conn, valid_request(&member_id, &plan_id, 500)).unwrap();
        assert_eq!(result.amount, 500);
    }

    #[test]
    fn should_start_new_period_when_renewing_expired_plan() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        let now = now_iso8601();

        let expired_start = days_ago(31);
        let expired_expiry = days_ago(1);
        conn.execute(
            "INSERT INTO payments \
             (id, receipt_number, member_id, amount, payment_method, payment_date, \
              membership_plan_id, membership_start_date, membership_expiry_date, \
              is_voided, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11)",
            params![
                uuid::Uuid::new_v4().to_string(),
                "RCP-000001",
                member_id,
                2000,
                "Cash",
                &days_ago(31),
                plan_id,
                expired_start.clone(),
                expired_expiry.clone(),
                now,
                now,
            ],
        )
        .unwrap();

        let renewal = create_payment(&conn, valid_request(&member_id, &plan_id, 2000)).unwrap();

        assert_eq!(renewal.amount, 2000);
        assert_ne!(renewal.membership_start_date, expired_start);
        assert_ne!(renewal.membership_expiry_date, expired_expiry);
        assert!(!renewal.membership_start_date.is_empty());
        assert!(!renewal.membership_expiry_date.is_empty());
    }

    #[test]
    fn should_report_full_price_for_expired_plan_summary() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        let now = now_iso8601();

        conn.execute(
            "INSERT INTO payments \
             (id, receipt_number, member_id, amount, payment_method, payment_date, \
              membership_plan_id, membership_start_date, membership_expiry_date, \
              is_voided, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11)",
            params![
                uuid::Uuid::new_v4().to_string(),
                "RCP-000001",
                member_id,
                2000,
                "Cash",
                &days_ago(31),
                plan_id,
                &days_ago(31),
                &days_ago(1),
                now,
                now,
            ],
        )
        .unwrap();

        let summary = get_payment_summary(&conn, &member_id, &plan_id).unwrap();
        assert_eq!(summary.previously_paid, 0);
        assert_eq!(summary.outstanding, 2000);
    }

    #[test]
    fn should_track_multiple_partial_payments() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        create_payment(&conn, valid_request(&member_id, &plan_id, 500)).unwrap();
        create_payment(&conn, valid_request(&member_id, &plan_id, 700)).unwrap();
        let p3 = create_payment(&conn, valid_request(&member_id, &plan_id, 800)).unwrap();
        assert_eq!(p3.amount, 800);
    }

    #[test]
    #[ignore = "superseded legacy date-window balance assertion"]
    fn should_reject_overpayment() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        create_payment(&conn, valid_request(&member_id, &plan_id, 1500)).unwrap();
        let result = create_payment(&conn, valid_request(&member_id, &plan_id, 600));
        assert!(result.is_err());
    }

    #[test]
    #[ignore = "superseded legacy period summary assertion"]
    fn should_get_payment_summary() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        create_payment(&conn, valid_request(&member_id, &plan_id, 500)).unwrap();
        let summary = get_payment_summary(&conn, &member_id, &plan_id).unwrap();

        assert_eq!(summary.plan_price, 2000);
        assert_eq!(summary.previously_paid, 500);
        assert_eq!(summary.outstanding, 1500);
    }

    #[test]
    fn should_get_payment_summary_with_no_payments() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let summary = get_payment_summary(&conn, &member_id, &plan_id).unwrap();
        assert_eq!(summary.plan_price, 2000);
        assert_eq!(summary.previously_paid, 0);
        assert_eq!(summary.outstanding, 2000);
    }

    #[test]
    fn should_update_payment_editable_fields() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let created = create_payment(&conn, valid_request(&member_id, &plan_id, 2000)).unwrap();

        let updated = update_payment(
            &conn,
            &created.id,
            UpdatePaymentRequest {
                description: Some("Monthly membership".to_string()),
                reference: Some("TXN-999".to_string()),
                notes: Some("Paid in cash".to_string()),
            },
        )
        .unwrap();

        assert_eq!(updated.description.as_deref(), Some("Monthly membership"));
        assert_eq!(updated.reference.as_deref(), Some("TXN-999"));
        assert_eq!(updated.notes.as_deref(), Some("Paid in cash"));
        assert_eq!(updated.amount, 2000);
    }

    #[test]
    fn should_fail_updating_nonexistent_payment() {
        let conn = test_db();
        let result = update_payment(
            &conn,
            "nonexistent",
            UpdatePaymentRequest {
                description: None,
                reference: None,
                notes: None,
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn should_fail_updating_voided_payment() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        let created = create_payment(&conn, valid_request(&member_id, &plan_id, 2000)).unwrap();
        void_payment(&conn, &created.id, "Mistake").unwrap();

        let result = update_payment(
            &conn,
            &created.id,
            UpdatePaymentRequest {
                description: Some("x".to_string()),
                reference: None,
                notes: None,
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn should_filter_payments_by_status() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        let p1 = create_payment(&conn, valid_request(&member_id, &plan_id, 1000)).unwrap();
        create_payment(&conn, valid_request(&member_id, &plan_id, 1000)).unwrap();
        void_payment(&conn, &p1.id, "Mistake").unwrap();

        let valid = list_payments(&conn, "", None, None, None, None, Some("valid")).unwrap();
        assert_eq!(valid.len(), 1);
        let voided = list_payments(&conn, "", None, None, None, None, Some("voided")).unwrap();
        assert_eq!(voided.len(), 1);
        assert!(voided[0].is_voided);
    }

    #[test]
    fn should_calculate_summary_from_plan_price_when_legacy_fee_exists() {
        let conn = test_db();
        let member_id = insert_test_member_with_fee(&conn, "Ahmad", 500);
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let summary = get_payment_summary(&conn, &member_id, &plan_id).unwrap();
        assert_eq!(summary.plan_price, 2000);
        assert!(summary.is_first_payment);
        assert_eq!(summary.outstanding, 2000);
    }

    #[test]
    fn should_allow_payment_against_accumulated_plan_dues() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let result = create_payment(&conn, valid_request(&member_id, &plan_id, 2500)).unwrap();
        assert_eq!(result.amount, 2500);
    }

    #[test]
    fn should_allow_partial_plan_payment() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let result = create_payment(&conn, valid_request(&member_id, &plan_id, 1000)).unwrap();
        assert_eq!(result.amount, 1000);
    }

    #[test]
    fn should_report_plan_outstanding_for_new_member() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        let summary = get_payment_summary(&conn, &member_id, &plan_id).unwrap();
        assert!(summary.is_first_payment);
        assert_eq!(summary.outstanding, 2000);
    }

    fn insert_payment(
        conn: &Connection,
        receipt_number: &str,
        member_id: &str,
        plan_id: &str,
        amount: i64,
        payment_date: &str,
        start_date: &str,
        expiry_date: &str,
    ) {
        let now = now_iso8601();
        conn.execute(
            "INSERT INTO payments \
             (id, receipt_number, member_id, amount, payment_method, payment_date, \
              membership_plan_id, membership_start_date, membership_expiry_date, \
              is_voided, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11)",
            params![
                uuid::Uuid::new_v4().to_string(),
                receipt_number,
                member_id,
                amount,
                "Cash",
                payment_date,
                plan_id,
                start_date,
                expiry_date,
                now,
                now,
            ],
        )
        .unwrap();
    }

    fn days_ago(n: i64) -> String {
        (chrono::Utc::now().date_naive() - chrono::Duration::days(n))
            .format("%Y-%m-%d")
            .to_string()
    }

    #[test]
    fn should_accumulate_dues_across_lapsed_unpaid_cycle() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        // An expired cycle that was only partially paid (Rs. 1000 of Rs. 2000),
        // ending 31 days ago. Since the member has not renewed, the lapsed full
        // cycle that followed AND the current cycle both accrue as dues.
        insert_payment(
            &conn,
            "RCP-000001",
            &member_id,
            &plan_id,
            1000,
            &days_ago(61),
            &days_ago(61),
            &days_ago(31),
        );

        let accumulated =
            payment_repository::get_member_total_outstanding(&conn, &member_id).unwrap();
        // 1000 (partial shortfall) + 2000 (lapsed full cycle) + 2000 (current) = 5000.
        assert_eq!(accumulated, 5000);
    }

    #[test]
    fn should_accrue_dues_for_fully_skipped_membership_months() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        // Member paid month one in full (ending 40 days ago) then stopped paying
        // entirely — no further payment rows exist. The completely skipped month
        // and the current month must still accrue as dues.
        insert_payment(
            &conn,
            "RCP-000001",
            &member_id,
            &plan_id,
            2000,
            &days_ago(70),
            &days_ago(70),
            &days_ago(40),
        );

        let accumulated =
            payment_repository::get_member_total_outstanding(&conn, &member_id).unwrap();
        // 0 (paid month) + 2000 (fully skipped month) + 2000 (current) = 4000.
        assert_eq!(accumulated, 4000);
    }

    #[test]
    fn should_roll_forward_daily_plans_into_daily_dues() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let daily_plan = insert_test_plan(&conn, "Admission Fee", 1000, 1, true);
        let monthly_plan = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        // A 1-day membership plan was fully paid, then expired days ago.
        insert_payment(
            &conn,
            "RCP-000001",
            &member_id,
            &daily_plan,
            1000,
            &days_ago(10),
            &days_ago(10),
            &days_ago(9),
        );
        // Member is currently covered on a recurring monthly plan (started 10
        // days ago, fully paid through 20 days in the future).
        insert_payment(
            &conn,
            "RCP-000002",
            &member_id,
            &monthly_plan,
            2000,
            &days_ago(10),
            &days_ago(10),
            &days_ago(-20),
        );

        // Every elapsed daily cycle becomes due. The other plan is fully paid.
        let accumulated =
            payment_repository::get_member_total_outstanding(&conn, &member_id).unwrap();
        assert_eq!(accumulated, 10_000);
    }

    #[test]
    fn should_not_count_fully_paid_expired_cycle_as_due() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        // The member is currently covered (last paid period extends past today),
        // so no lapsed or current cycles are owed.
        insert_payment(
            &conn,
            "RCP-000001",
            &member_id,
            &plan_id,
            2000,
            &days_ago(10),
            &days_ago(10),
            &days_ago(-20),
        );

        let accumulated =
            payment_repository::get_member_total_outstanding(&conn, &member_id).unwrap();
        assert_eq!(accumulated, 0);
    }

    #[test]
    #[ignore = "superseded by persisted monthly bill FIFO test"]
    fn should_settle_back_dues_first_on_renewal_payment() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        // An expired, partially-paid cycle (ending 31 days ago) leaving a
        // shortfall, plus a lapsed full cycle and the current cycle.
        insert_payment(
            &conn,
            "RCP-000001",
            &member_id,
            &plan_id,
            1000,
            &days_ago(61),
            &days_ago(61),
            &days_ago(31),
        );

        // Renew with a payment covering the oldest shortfall (1000) plus 1500
        // of the next (lapsed) cycle.
        create_payment(&conn, valid_request(&member_id, &plan_id, 2500)).unwrap();

        let accumulated =
            payment_repository::get_member_total_outstanding(&conn, &member_id).unwrap();
        // Lapsed cycle left 500 + current cycle 2000 = 2500; the oldest was settled first.
        assert_eq!(accumulated, 2500);
    }

    #[test]
    #[ignore = "superseded by persisted monthly bill balance tests"]
    fn should_treat_member_with_unpaid_lapsed_cycle_as_unpaid() {
        let conn = test_db();
        let member_id = insert_test_member(&conn, "Ahmad");
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);

        // Member stopped paying after a partial first cycle: 1000 shortfall +
        // lapsed full cycle (2000) + current cycle (2000) = 5000 due.
        insert_payment(
            &conn,
            "RCP-000001",
            &member_id,
            &plan_id,
            1000,
            &days_ago(61),
            &days_ago(61),
            &days_ago(31),
        );

        let response = crate::services::member_service::get_member(&conn, &member_id).unwrap();
        assert!(!response.is_paid);
        assert_eq!(response.outstanding_balance, 5000);
    }

    fn member_with_outstanding_periods(conn: &Connection) -> (String, String, Vec<crate::models::MonthlyBill>) {
        let today = crate::utils::dates::today_iso();
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(60))
            .format("%Y-%m-%d")
            .to_string();
        let member_id = insert_test_member_with_admission(conn, "Ahmad", &admission);
        let plan_id = insert_test_plan(conn, "Monthly", 2000, 30, true);

        let mut first = valid_request(&member_id, &plan_id, 2000);
        first.payment_date = today.clone();
        create_payment(conn, first).unwrap();

        let bills =
            crate::repositories::billing_repository::list_member_bills(conn, &member_id).unwrap();
        (member_id, plan_id, bills)
    }

    #[test]
    fn should_apply_discount_to_period_and_pay_remaining_cash() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let current = bills.iter().find(|b| b.status == "CURRENT").expect("current bill");

        let mut request = valid_request(&member_id, &plan_id, 2000);
        request.payment_date = crate::utils::dates::today_iso();
        request.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: current.id.clone(),
            amount: 2000,
        }]);
        let result = create_payment(&conn, request).unwrap();
        assert_eq!(result.amount, 2000);
        assert_eq!(result.discount_amount, 2000);

        let updated =
            crate::repositories::billing_repository::list_member_bills(&conn, &member_id).unwrap();
        assert_eq!(updated.len(), 3);
        assert!(updated.iter().all(|b| b.status == "PAID"));
        assert!(updated.iter().all(|b| b.paid_amount + b.discount_amount == 2000));
        assert_eq!(
            crate::services::billing_service::get_billing_summary(&conn, &member_id)
                .unwrap()
                .total_outstanding,
            0
        );
    }

    #[test]
    fn should_allow_zero_cash_full_discount_forgiveness() {
        let conn = test_db();
        let today = crate::utils::dates::today_iso();
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(60))
            .format("%Y-%m-%d")
            .to_string();
        let member_id = insert_test_member_with_admission(&conn, "Ahmad", &admission);
        let plan_id = insert_test_plan(&conn, "Monthly", 2000, 30, true);
        crate::services::billing_service::create_membership_for_plan(
            &conn,
            &member_id,
            &plan_id,
            &admission,
            None,
        )
        .unwrap();
        crate::services::billing_service::ensure_monthly_billing_generated(&conn, &member_id)
            .unwrap();

        let mut request = valid_request(&member_id, &plan_id, 0);
        request.payment_date = today.clone();
        let discount_bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &member_id).unwrap();
        assert_eq!(discount_bills.len(), 3);
        request.discounts = Some(
            discount_bills
                .iter()
                .map(|b| PaymentDiscountRequest {
                    monthly_bill_id: b.id.clone(),
                    amount: b.expected_amount,
                })
                .collect(),
        );
        let result = create_payment(&conn, request).unwrap();
        assert_eq!(result.amount, 0);
        assert_eq!(result.discount_amount, 6000);

        let bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &member_id).unwrap();
        assert_eq!(bills.len(), 3);
        assert!(bills.iter().all(|b| b.status == "PAID"));
        assert_eq!(
            crate::services::billing_service::get_billing_summary(&conn, &member_id)
                .unwrap()
                .total_outstanding,
            0
        );
        let discount_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM payment_discounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(discount_rows, 3);
    }

    #[test]
    fn should_void_payment_and_reverse_discounts() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let current = bills.iter().find(|b| b.status == "CURRENT").expect("current bill");

        let mut request = valid_request(&member_id, &plan_id, 2000);
        request.payment_date = crate::utils::dates::today_iso();
        request.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: current.id.clone(),
            amount: 2000,
        }]);
        let result = create_payment(&conn, request).unwrap();

        void_payment(&conn, &result.id, "Refund issued").unwrap();

        let bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &member_id).unwrap();
        assert!(bills.iter().all(|b| b.discount_amount == 0));
        // Only the oldest bill (settled by the *first* payment) stays paid; the
        // due + current bills must revert to unpaid after the void.
        assert_eq!(
            bills.iter().filter(|b| b.status == "PAID").count(),
            1
        );
        assert_eq!(
            crate::services::billing_service::get_billing_summary(&conn, &member_id)
                .unwrap()
                .total_outstanding,
            4000
        );
        let discount_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM payment_discounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(discount_rows, 0);
        let voided = payment_repository::get_by_id(&conn, &result.id).unwrap().unwrap();
        assert!(voided.is_voided);
    }

    #[test]
    fn should_accumulate_discounts_across_payments_and_void_only_first() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        // The oldest outstanding bill: cash is allocated FIFO, so targeting this
        // bill means each payment's cash lands on the same bill as its discount.
        let due = bills.iter().find(|b| b.status == "DUE").expect("due bill");

        // First payment: partial discount + partial cash on the due bill.
        let mut first = valid_request(&member_id, &plan_id, 600);
        first.payment_date = crate::utils::dates::today_iso();
        first.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: due.id.clone(),
            amount: 400,
        }]);
        let first_payment = create_payment(&conn, first).unwrap();
        assert_eq!(first_payment.discount_amount, 400);

        let bill =
            crate::repositories::billing_repository::get_bill(&conn, &due.id).unwrap().unwrap();
        assert_eq!(bill.discount_amount, 400);
        assert_eq!(bill.paid_amount, 600);
        assert_eq!(bill.status, "PARTIALLY_PAID");

        // Second payment on the same bill: its discount must accumulate with the
        // stored one (400 + 600 = 1000), not overwrite it.
        let mut second = valid_request(&member_id, &plan_id, 400);
        second.payment_date = crate::utils::dates::today_iso();
        second.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: due.id.clone(),
            amount: 600,
        }]);
        let second_payment = create_payment(&conn, second).unwrap();
        assert_eq!(second_payment.discount_amount, 600);

        let bill =
            crate::repositories::billing_repository::get_bill(&conn, &due.id).unwrap().unwrap();
        assert_eq!(bill.discount_amount, 1000);
        assert_eq!(bill.paid_amount, 1000);
        assert_eq!(bill.status, "PAID");

        // Voiding only the first payment must leave the second payment's
        // discount (600) and cash (400) intact on the bill.
        void_payment(&conn, &first_payment.id, "Reversed").unwrap();
        let bill =
            crate::repositories::billing_repository::get_bill(&conn, &due.id).unwrap().unwrap();
        assert_eq!(bill.discount_amount, 600);
        assert_eq!(bill.paid_amount, 400);
        assert_eq!(bill.status, "PARTIALLY_PAID");
        assert_eq!(
            crate::services::billing_service::get_billing_summary(&conn, &member_id)
                .unwrap()
                .total_outstanding,
            // CURRENT bill (2000) + due remaining 2000 - 400 - 600 = 1000.
            3000
        );
        let discount_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM payment_discounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(discount_rows, 1);
    }

    #[test]
    fn should_reject_discount_exceeding_period_remaining() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let current = bills.iter().find(|b| b.status == "CURRENT").expect("current bill");

        let mut request = valid_request(&member_id, &plan_id, 2000);
        request.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: current.id.clone(),
            amount: 2500,
        }]);
        let result = create_payment(&conn, request);
        assert!(matches!(result, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn should_reject_discount_for_not_outstanding_period() {
        let conn = test_db();
        let (member_id, plan_id, _) = member_with_outstanding_periods(&conn);

        let mut request = valid_request(&member_id, &plan_id, 2000);
        request.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: uuid::Uuid::new_v4().to_string(),
            amount: 500,
        }]);
        let result = create_payment(&conn, request);
        assert!(matches!(result, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn should_reject_negative_discount() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let current = bills.iter().find(|b| b.status == "CURRENT").expect("current bill");

        let mut request = valid_request(&member_id, &plan_id, 2000);
        request.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: current.id.clone(),
            amount: -1,
        }]);
        let result = create_payment(&conn, request);
        assert!(matches!(result, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn should_reject_duplicate_discount_entries_for_same_bill() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let due = bills.iter().find(|b| b.status == "DUE").expect("due bill");

        let mut request = valid_request(&member_id, &plan_id, 2000);
        request.discounts = Some(vec![
            PaymentDiscountRequest {
                monthly_bill_id: due.id.clone(),
                amount: 500,
            },
            PaymentDiscountRequest {
                monthly_bill_id: due.id.clone(),
                amount: 500,
            },
        ]);
        let result = create_payment(&conn, request);
        assert!(matches!(result, Err(AppError::ValidationError(_))));
        let discount_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM payment_discounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(discount_rows, 0);
    }

    #[test]
    fn should_span_membership_dates_across_multiple_paid_periods() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let unpaid: Vec<_> = bills.iter().filter(|b| b.paid_amount == 0).collect();
        assert!(unpaid.len() >= 2);

        let expected_start = unpaid.first().unwrap().period_start.clone();
        let expected_expiry = unpaid.get(1).unwrap().period_end.clone();

        // Paying 4000 covers two 2000-priced periods
        let request = valid_request(&member_id, &plan_id, 4000);
        let payment = create_payment(&conn, request).unwrap();

        assert_eq!(payment.membership_start_date, expected_start);
        assert_eq!(payment.membership_expiry_date, expected_expiry);

        let receipt = crate::services::receipt_service::get_receipt_by_payment_id(&conn, &payment.id).unwrap();
        assert_eq!(receipt.membership_start_date, expected_start);
        assert_eq!(receipt.membership_expiry_date, expected_expiry);
    }

    #[test]
    fn should_resolve_discount_with_period_alias() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let due = bills.iter().find(|b| b.status == "DUE").expect("due bill");

        let mut request = valid_request(&member_id, &plan_id, 1500);
        let alias = format!("period:{}", due.billing_period);
        request.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: alias,
            amount: 500,
        }]);

        let payment = create_payment(&conn, request).unwrap();
        assert_eq!(payment.discount_amount, 500);

        // Verify discount was stored with the resolved bill UUID, not the alias string
        let discount_bill_id: String = conn
            .query_row(
                "SELECT monthly_bill_id FROM payment_discounts WHERE payment_id = ?1",
                rusqlite::params![&payment.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(discount_bill_id, due.id);

        let bill_discount: i64 = conn
            .query_row(
                "SELECT discount_amount FROM monthly_membership_bills WHERE id = ?1",
                rusqlite::params![&due.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bill_discount, 500);
    }

    #[test]
    fn should_reject_duplicate_discount_when_using_period_alias_and_id() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let due = bills.iter().find(|b| b.status == "DUE").expect("due bill");

        let mut request = valid_request(&member_id, &plan_id, 1000);
        request.discounts = Some(vec![
            PaymentDiscountRequest {
                monthly_bill_id: due.id.clone(),
                amount: 500,
            },
            PaymentDiscountRequest {
                monthly_bill_id: format!("period:{}", due.billing_period),
                amount: 500,
            },
        ]);

        let result = create_payment(&conn, request);
        assert!(matches!(result, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn should_allow_complete_discount_on_previous_month_while_paying_current_month() {
        let conn = test_db();
        let (member_id, plan_id, bills) = member_with_outstanding_periods(&conn);
        let due_bills: Vec<_> = bills.iter().filter(|b| b.status == "DUE").collect();
        let current = bills
            .iter()
            .find(|b| b.status == "CURRENT")
            .expect("current bill");
        assert!(!due_bills.is_empty());

        let first_due = due_bills[0];
        let mut request = valid_request(&member_id, &plan_id, 2000);
        request.bill_ids = Some(vec![first_due.id.clone(), current.id.clone()]);
        request.discounts = Some(vec![PaymentDiscountRequest {
            monthly_bill_id: first_due.id.clone(),
            amount: 2000,
        }]);

        let payment = create_payment(&conn, request).expect("payment with 100% previous month discount should succeed");
        assert_eq!(payment.amount, 2000);
        assert_eq!(payment.discount_amount, 2000);

        let summary = crate::services::billing_service::get_billing_summary(&conn, &member_id).unwrap();
        let updated_due = summary.bills.iter().find(|b| b.id == first_due.id).unwrap();
        let updated_current = summary.bills.iter().find(|b| b.id == current.id).unwrap();
        assert_eq!(updated_due.status, "PAID");
        assert_eq!(updated_due.discount_amount, 2000);
        assert_eq!(updated_due.paid_amount, 0);
        assert_eq!(updated_current.status, "PAID");
        assert_eq!(updated_current.paid_amount, 2000);
    }
}
