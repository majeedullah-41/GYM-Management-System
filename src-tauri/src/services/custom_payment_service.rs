use chrono::{Duration, NaiveDate};
use rusqlite::Connection;

use crate::dto::custom_payment::{CreateCustomPaymentRequest, CustomCoveragePreview};
use crate::dto::payment::PaymentResponse;
use crate::errors::AppError;
use crate::models::{Membership, MonthlyBill, Payment, Receipt};
use crate::repositories::{
    billing_repository, member_repository, membership_plan_repository, payment_repository,
    receipt_repository,
};
use crate::services::{billing_service, payment_service};
use crate::utils::constants::{is_valid_payment_method, PAYMENT_METHODS};
use crate::utils::dates::{now_iso8601, today_iso};

fn parse_date(value: &str) -> Result<NaiveDate, AppError> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::ValidationError("Invalid date format. Use YYYY-MM-DD".into()))
}

fn resolve_payment_date(value: Option<&str>) -> Result<String, AppError> {
    let raw = value.map(str::trim).unwrap_or_default();
    if raw.is_empty() {
        return Ok(today_iso());
    }
    Ok(parse_date(raw)?.format("%Y-%m-%d").to_string())
}

/// Day-prorated fee for an inclusive coverage window.
#[allow(dead_code)]
pub fn prorated_amount(agreed_fee: i64, cycle_days: i64, days: i64) -> i64 {
    billing_service::prorated_amount(agreed_fee, cycle_days, days)
}

fn load_membership(conn: &Connection, member_id: &str) -> Result<Membership, AppError> {
    let member = member_repository::get_operational_by_id(conn, member_id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Member '{member_id}' not found")))?;
    if member.is_archived {
        return Err(AppError::ValidationError(
            "Cannot record a payment for an archived member".into(),
        ));
    }
    billing_repository::get_open_membership(conn, member_id)?.ok_or_else(|| {
        AppError::ValidationError("Member has no active membership to extend".into())
    })
}

/// First uncovered day after any paid/partially-paid bill for the membership,
/// or the billing start date when nothing has been paid yet.
fn next_start_date(conn: &Connection, membership: &Membership) -> Result<String, AppError> {
    match billing_repository::latest_paid_bill_end(conn, &membership.id)? {
        Some(end) => Ok((parse_date(&end)? + Duration::days(1))
            .format("%Y-%m-%d")
            .to_string()),
        None => Ok(membership.billing_start_date.clone()),
    }
}

fn window_days(from: NaiveDate, to: NaiveDate) -> Result<i64, AppError> {
    if to < from {
        return Err(AppError::ValidationError(
            "The 'to' date cannot be before the 'from' date".into(),
        ));
    }
    Ok((to - from).num_days() + 1)
}

fn ensure_within_billing_start(membership: &Membership, from: NaiveDate) -> Result<(), AppError> {
    let billing_start = parse_date(&membership.billing_start_date)?;
    if from < billing_start {
        return Err(AppError::ValidationError(format!(
            "Coverage cannot start before the membership billing start date ({}).",
            membership.billing_start_date
        )));
    }
    Ok(())
}

fn normalize_optional(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn same_optional(left: Option<&str>, right: Option<&str>) -> bool {
    normalize_optional(left) == normalize_optional(right)
}

pub fn preview(
    conn: &Connection,
    member_id: &str,
    from_date: &str,
    to_date: &str,
) -> Result<CustomCoveragePreview, AppError> {
    billing_service::ensure_monthly_billing_generated(conn, member_id)?;
    let membership = load_membership(conn, member_id)?;
    let from = parse_date(from_date)?;
    ensure_within_billing_start(&membership, from)?;
    let plan = membership_plan_repository::get_by_id(conn, &membership.membership_plan_id)?
        .ok_or_else(|| {
            AppError::NotFoundError(format!(
                "Membership plan '{}' not found",
                membership.membership_plan_id
            ))
        })?;
    if !plan.is_active {
        return Err(AppError::ValidationError(
            "Cannot calculate a payment for an inactive plan".into(),
        ));
    }

    let to = parse_date(to_date)?;
    let days = window_days(from, to)?;
    let from_str = from.format("%Y-%m-%d").to_string();
    let to_str = to.format("%Y-%m-%d").to_string();
    let cycle_days = i64::from(membership.billing_cycle_days);
    // Keep custom coverage fee equal to the member's agreed monthly fee regardless of day count.
    let amount = membership.agreed_fee;
    let next_start = next_start_date(conn, &membership)?;
    let overlaps =
        billing_repository::paid_bill_overlaps_range(conn, &membership.id, &from_str, &to_str)?;

    Ok(CustomCoveragePreview {
        member_id: member_id.to_string(),
        membership_plan_id: membership.membership_plan_id.clone(),
        plan_name: plan.name,
        agreed_fee: membership.agreed_fee,
        billing_cycle_days: cycle_days,
        from_date: from_str,
        to_date: to_str,
        days,
        amount,
        next_start_date: next_start.clone(),
        overlaps,
        error: overlaps.then(|| {
            format!("This window overlaps a paid period. Start on or after {next_start}.")
        }),
    })
}

fn custom_payment_fingerprint(
    request: &CreateCustomPaymentRequest,
    from_str: &str,
    to_str: &str,
) -> String {
    payment_service::hash_idempotency_fingerprint(&serde_json::json!({
        "flow": "custom",
        "member_id": request.member_id,
        "membership_plan_id": request.membership_plan_id,
        "from_date": from_str,
        "to_date": to_str,
        "payment_method": request.payment_method,
        "payment_month": normalize_optional(request.payment_month.as_deref()).unwrap_or_default(),
        "notes": normalize_optional(request.notes.as_deref()).unwrap_or_default(),
    }))
}

pub fn create(
    conn: &Connection,
    request: CreateCustomPaymentRequest,
) -> Result<PaymentResponse, AppError> {
    if !is_valid_payment_method(&request.payment_method) {
        return Err(AppError::ValidationError(format!(
            "Invalid payment method '{}'. Must be one of: {}",
            request.payment_method,
            PAYMENT_METHODS.join(", ")
        )));
    }
    let from = parse_date(&request.from_date)?;
    let to = parse_date(&request.to_date)?;
    let _days = window_days(from, to)?;
    let from_str = from.format("%Y-%m-%d").to_string();
    let to_str = to.format("%Y-%m-%d").to_string();
    let payment_date = resolve_payment_date(request.payment_date.as_deref())?;
    let payment_month = normalize_optional(request.payment_month.as_deref());
    let notes = normalize_optional(request.notes.as_deref());

    let request_fingerprint = custom_payment_fingerprint(&request, &from_str, &to_str);
    if let Some(ref key) = request.idempotency_key {
        if key.trim().is_empty() {
            return Err(AppError::ValidationError(
                "Invalid payment request key".into(),
            ));
        }
        if let Some(existing) = payment_repository::get_by_idempotency_key(conn, key)? {
            let payment_date_supplied = normalize_optional(request.payment_date.as_deref()).is_some();
            let stored_fp = payment_repository::get_idempotency_fingerprint(conn, &existing.id)?;
            let same_payload = match stored_fp {
                Some(fp) => fp == request_fingerprint,
                None => {
                    let has_custom_bill =
                        billing_repository::list_payment_bill_allocations(conn, &existing.id)?
                            .into_iter()
                            .filter_map(|(bill_id, _, _)| {
                                billing_repository::get_bill(conn, &bill_id).ok().flatten()
                            })
                            .any(|b| b.coverage_kind == "custom");
                    has_custom_bill
                        && existing.member_id == request.member_id
                        && existing.membership_plan_id == request.membership_plan_id
                        && existing.membership_start_date == from_str
                        && existing.membership_expiry_date == to_str
                        && existing.payment_method == request.payment_method
                        && same_optional(existing.payment_month.as_deref(), payment_month.as_deref())
                }
            };
            let same_request = same_payload
                && (!payment_date_supplied || existing.payment_date == payment_date)
                && request
                    .expected_amount
                    .map_or(true, |expected| expected == existing.amount);
            if !same_request {
                return Err(AppError::ConflictError(
                    "This payment request key was already used for a different request".into(),
                ));
            }
            return payment_service::resolve_single(conn, existing);
        }
    }

    let tx = conn.unchecked_transaction()?;
    billing_service::ensure_monthly_billing_generated(&tx, &request.member_id)?;
    let membership = load_membership(&tx, &request.member_id)?;
    ensure_within_billing_start(&membership, from)?;
    if membership.membership_plan_id != request.membership_plan_id {
        return Err(AppError::ValidationError(
            "Selected plan does not match the member's active membership".into(),
        ));
    }
    let plan = membership_plan_repository::get_by_id(&tx, &membership.membership_plan_id)?
        .ok_or_else(|| {
            AppError::NotFoundError(format!(
                "Membership plan '{}' not found",
                membership.membership_plan_id
            ))
        })?;
    if !plan.is_active {
        return Err(AppError::ValidationError(
            "Cannot record a payment for an inactive plan".into(),
        ));
    }

    if billing_repository::paid_bill_overlaps_range(&tx, &membership.id, &from_str, &to_str)? {
        // If a concurrent request with the same idempotency key already committed this
        // custom window, recover and return its receipt instead of failing on overlap.
        if let Some(ref key) = request.idempotency_key {
            if let Some(existing) = payment_repository::get_by_idempotency_key(&tx, key)? {
                let payment_date_supplied =
                    normalize_optional(request.payment_date.as_deref()).is_some();
                let stored_fp =
                    payment_repository::get_idempotency_fingerprint(&tx, &existing.id)?;
                if stored_fp.as_deref() == Some(request_fingerprint.as_str())
                    && (!payment_date_supplied || existing.payment_date == payment_date)
                    && request
                        .expected_amount
                        .map_or(true, |expected| expected == existing.amount)
                {
                    drop(tx);
                    return payment_service::resolve_single(conn, existing);
                }
                return Err(AppError::ConflictError(
                    "This payment request key was already used for a different request".into(),
                ));
            }
        }
        let next = next_start_date(&tx, &membership)?;
        return Err(AppError::ConflictError(format!(
            "Coverage {from_str} to {to_str} overlaps a paid period. Choose a start on or after {next}."
        )));
    }

    // Replace any untouched unpaid bills covered by this custom date window so
    // adjusting the billing cycle date does not leave behind duplicate unpaid dues.
    billing_repository::delete_overlapping_unpaid_bills(&tx, &membership.id, &from_str, &to_str)?;

    // Keep custom coverage fee equal to the member's agreed monthly fee regardless of day count.
    let amount = membership.agreed_fee;
    if let Some(expected) = request.expected_amount {
        if expected != amount {
            return Err(AppError::ConflictError(
                "The plan fee changed after the quote was calculated. Refresh the coverage preview and try again."
                    .into(),
            ));
        }
    }
    let now = now_iso8601();
    let today = today_iso();
    let postpaid = billing_service::is_postpaid(&tx);
    let status = if amount == 0 {
        "PAID"
    } else if to_str.as_str() < today.as_str() {
        "DUE"
    } else {
        "CURRENT"
    };
    let bill = MonthlyBill {
        id: uuid::Uuid::new_v4().to_string(),
        membership_id: membership.id.clone(),
        member_id: membership.member_id.clone(),
        membership_plan_id: membership.membership_plan_id.clone(),
        billing_period: billing_service::cycle_key(from),
        period_start: from_str.clone(),
        period_end: to_str.clone(),
        due_date: if postpaid {
            to_str.clone()
        } else {
            from_str.clone()
        },
        expected_amount: amount,
        paid_amount: 0,
        discount_amount: 0,
        status: status.to_string(),
        coverage_kind: "custom".to_string(),
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    if !billing_repository::insert_bill(&tx, &bill)? {
        return Err(AppError::ConflictError(
            "This coverage window is already recorded".into(),
        ));
    }

    let receipt_number = payment_repository::next_receipt_number(&tx)?;
    let payment = Payment {
        id: uuid::Uuid::new_v4().to_string(),
        receipt_number: receipt_number.clone(),
        member_id: request.member_id.clone(),
        amount,
        discount_amount: 0,
        payment_method: request.payment_method.clone(),
        payment_date: payment_date.clone(),
        membership_plan_id: membership.membership_plan_id.clone(),
        membership_start_date: from_str.clone(),
        membership_expiry_date: to_str.clone(),
        payment_month,
        description: None,
        reference: None,
        notes,
        is_voided: false,
        voided_at: None,
        void_reason: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    payment_repository::create(&tx, &payment)?;
    if let Err(err) = payment_repository::set_idempotency_metadata(
        &tx,
        &payment.id,
        request.idempotency_key.as_deref(),
        request
            .idempotency_key
            .as_ref()
            .map(|_| request_fingerprint.as_str()),
    ) {
        if let Some(ref key) = request.idempotency_key {
            drop(tx);
            if let Some(existing) = payment_repository::get_by_idempotency_key(conn, key)? {
                let payment_date_supplied =
                    normalize_optional(request.payment_date.as_deref()).is_some();
                let stored_fp =
                    payment_repository::get_idempotency_fingerprint(conn, &existing.id)?;
                if stored_fp.as_deref() == Some(request_fingerprint.as_str())
                    && (!payment_date_supplied || existing.payment_date == payment_date)
                    && request
                        .expected_amount
                        .map_or(true, |expected| expected == existing.amount)
                {
                    return payment_service::resolve_single(conn, existing);
                }
                return Err(AppError::ConflictError(
                    "This payment request key was already used for a different request".into(),
                ));
            }
        }
        return Err(err);
    }
    billing_service::allocate_payment(&tx, &payment.id, std::slice::from_ref(&bill), amount, &now)?;
    billing_service::ensure_monthly_billing_generated(&tx, &request.member_id)?;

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
        "Custom coverage payment {} recorded: Rs. {} for {}..{}",
        receipt_number,
        amount,
        from_str,
        to_str
    );

    payment_service::resolve_single(conn, payment)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::migrations;
    use rusqlite::{params, Connection};

    fn test_db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        migrations::run_migrations(&mut conn).unwrap();
        conn
    }

    fn setup(conn: &Connection) -> (String, String) {
        let now = now_iso8601();
        let member_id = "member-1".to_string();
        let plan_id = "plan-1".to_string();
        conn.execute(
            "INSERT INTO membership_plans(id,name,duration_days,price,is_active,created_at,updated_at) \
             VALUES(?1,'Monthly',30,3000,1,?2,?2)",
            params![plan_id, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO members(id,member_number,full_name,membership_plan_id,is_archived,created_at,updated_at) \
             VALUES(?1,'GYM-1','Ali',?2,0,?3,?3)",
            params![member_id, plan_id, now],
        )
        .unwrap();
        billing_service::create_membership_for_plan(
            conn,
            &member_id,
            &plan_id,
            &today_iso(),
            None,
        )
        .unwrap();
        (member_id, plan_id)
    }

    #[test]
    fn prorates_by_day_and_rounds() {
        assert_eq!(prorated_amount(3000, 30, 30), 3000);
        assert_eq!(prorated_amount(3000, 30, 15), 1500);
        assert_eq!(prorated_amount(3000, 30, 1), 100);
        assert_eq!(prorated_amount(0, 30, 10), 0);
    }

    #[test]
    fn creates_custom_bill_payment_and_receipt() {
        let conn = test_db();
        let (member_id, plan_id) = setup(&conn);
        let start = parse_date(&today_iso()).unwrap() + Duration::days(30);
        let end = start + Duration::days(9);
        let preview = preview(
            &conn,
            &member_id,
            &start.format("%Y-%m-%d").to_string(),
            &end.format("%Y-%m-%d").to_string(),
        )
        .unwrap();
        assert_eq!(preview.days, 10);
        assert_eq!(preview.amount, 3000);

        // Windows longer than 30 days also keep the same monthly fee.
        let long_end = start + Duration::days(44);
        let long_preview = super::preview(
            &conn,
            &member_id,
            &start.format("%Y-%m-%d").to_string(),
            &long_end.format("%Y-%m-%d").to_string(),
        )
        .unwrap();
        assert_eq!(long_preview.days, 45);
        assert_eq!(long_preview.amount, 3000);

        let payment = create(
            &conn,
            CreateCustomPaymentRequest {
                member_id: member_id.clone(),
                membership_plan_id: plan_id,
                from_date: start.format("%Y-%m-%d").to_string(),
                to_date: end.format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("custom-1".into()),
            },
        )
        .unwrap();
        assert_eq!(payment.amount, 3000);
        assert_eq!(payment.membership_start_date, start.format("%Y-%m-%d").to_string());
        assert_eq!(payment.membership_expiry_date, end.format("%Y-%m-%d").to_string());

        let bills = billing_repository::list_member_bills(&conn, &member_id).unwrap();
        let custom = bills
            .iter()
            .find(|b| b.coverage_kind == "custom")
            .expect("custom bill");
        assert_eq!(custom.expected_amount, 3000);
        assert_eq!(custom.paid_amount, 3000);
        assert_eq!(custom.status, "PAID");
        assert_eq!(
            billing_service::paid_through(&conn, &member_id).unwrap().as_deref(),
            Some(end.format("%Y-%m-%d").to_string().as_str())
        );
    }

    #[test]
    fn rejects_overlapping_window() {
        let conn = test_db();
        let (member_id, plan_id) = setup(&conn);
        let today = parse_date(&today_iso()).unwrap();
        // Settle the initial cycle first so overlapping it must be rejected.
        let initial_bills = billing_repository::list_member_bills(&conn, &member_id).unwrap();
        billing_repository::set_bill_paid(
            &conn,
            &initial_bills[0].id,
            3000,
            "PAID",
            &now_iso8601(),
        )
        .unwrap();

        let result = create(
            &conn,
            CreateCustomPaymentRequest {
                member_id,
                membership_plan_id: plan_id,
                from_date: today.format("%Y-%m-%d").to_string(),
                to_date: (today + Duration::days(5)).format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("overlap".into()),
            },
        );
        assert!(matches!(result, Err(AppError::ConflictError(_))));
    }

    #[test]
    fn adjusting_unpaid_current_period_replaces_it_without_double_charging() {
        let conn = test_db();
        let (member_id, plan_id) = setup(&conn);
        let today = parse_date(&today_iso()).unwrap();
        let adjusted_end = today + Duration::days(14);

        // Initial cycle is unpaid; adjusting its end date replaces it cleanly.
        let preview = super::preview(
            &conn,
            &member_id,
            &today.format("%Y-%m-%d").to_string(),
            &adjusted_end.format("%Y-%m-%d").to_string(),
        )
        .unwrap();
        assert!(!preview.overlaps);
        assert_eq!(preview.amount, 3000);

        let payment = create(
            &conn,
            CreateCustomPaymentRequest {
                member_id: member_id.clone(),
                membership_plan_id: plan_id,
                from_date: today.format("%Y-%m-%d").to_string(),
                to_date: adjusted_end.format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: Some(3000),
                idempotency_key: Some("adjust-unpaid".into()),
            },
        )
        .unwrap();
        assert_eq!(payment.amount, 3000);

        let bills = billing_repository::list_member_bills(&conn, &member_id).unwrap();
        assert_eq!(bills.len(), 1, "original unpaid cycle should be replaced");
        assert_eq!(bills[0].period_start, today.format("%Y-%m-%d").to_string());
        assert_eq!(bills[0].period_end, adjusted_end.format("%Y-%m-%d").to_string());
        assert_eq!(bills[0].status, "PAID");
        assert_eq!(billing_service::outstanding_amount(&conn, &member_id).unwrap(), 0);
    }

    #[test]
    fn cycles_continue_after_a_custom_window_without_overlap() {
        let conn = test_db();
        let (member_id, _) = setup(&conn);
        let start = parse_date(&today_iso()).unwrap() + Duration::days(30);
        let end = start + Duration::days(44);
        create(
            &conn,
            CreateCustomPaymentRequest {
                member_id: member_id.clone(),
                membership_plan_id: "plan-1".into(),
                from_date: start.format("%Y-%m-%d").to_string(),
                to_date: end.format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("custom-long".into()),
            },
        )
        .unwrap();

        let future = end + Duration::days(40);
        billing_service::ensure_billing_generated_at(&conn, &member_id, future).unwrap();
        let bills = billing_repository::list_member_bills(&conn, &member_id).unwrap();
        for pair in bills.windows(2) {
            assert!(
                pair[0].period_end < pair[1].period_start,
                "bills overlap: {:?} / {:?}",
                pair[0],
                pair[1]
            );
        }
        assert!(
            bills
                .iter()
                .any(|b| b.period_start == (end + Duration::days(1)).format("%Y-%m-%d").to_string()),
            "generation should continue the day after the custom window"
        );
    }

    #[test]
    fn prorated_amount_does_not_wrap_on_overflow() {
        assert_eq!(prorated_amount(i64::MAX, 1, 2), i64::MAX);
    }

    #[test]
    fn rejects_coverage_before_billing_start() {
        let conn = test_db();
        let (member_id, plan_id) = setup(&conn);
        let today = parse_date(&today_iso()).unwrap();
        let result = create(
            &conn,
            CreateCustomPaymentRequest {
                member_id,
                membership_plan_id: plan_id,
                from_date: (today - Duration::days(1)).format("%Y-%m-%d").to_string(),
                to_date: (today - Duration::days(1)).format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("before-start".into()),
            },
        );
        assert!(matches!(result, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn idempotency_key_must_match_the_same_request() {
        let conn = test_db();
        let (member_id, plan_id) = setup(&conn);
        let start = parse_date(&today_iso()).unwrap() + Duration::days(30);
        let end = start + Duration::days(9);
        let request = CreateCustomPaymentRequest {
            member_id: member_id.clone(),
            membership_plan_id: plan_id,
            from_date: start.format("%Y-%m-%d").to_string(),
            to_date: end.format("%Y-%m-%d").to_string(),
            payment_method: "Cash".into(),
            payment_date: None,
            payment_month: None,
            notes: None,
            expected_amount: None,
            idempotency_key: Some("same-key".into()),
        };
        create(&conn, request).unwrap();

        let different = CreateCustomPaymentRequest {
            member_id,
            membership_plan_id: "plan-1".into(),
            from_date: start.format("%Y-%m-%d").to_string(),
            to_date: (end + Duration::days(1)).format("%Y-%m-%d").to_string(),
            payment_method: "Cash".into(),
            payment_date: None,
            payment_month: None,
            notes: None,
            expected_amount: None,
            idempotency_key: Some("same-key".into()),
        };
        assert!(matches!(
            create(&conn, different),
            Err(AppError::ConflictError(_))
        ));
    }

    #[test]
    fn idempotency_omitted_date_replays_but_explicit_date_must_match() {
        let conn = test_db();
        let (member_id, plan_id) = setup(&conn);
        let start = parse_date(&today_iso()).unwrap() + Duration::days(30);
        let end = start + Duration::days(9);
        let request = |payment_date: Option<&str>| CreateCustomPaymentRequest {
            member_id: member_id.clone(),
            membership_plan_id: plan_id.clone(),
            from_date: start.format("%Y-%m-%d").to_string(),
            to_date: end.format("%Y-%m-%d").to_string(),
            payment_method: "Cash".into(),
            payment_date: payment_date.map(str::to_string),
            payment_month: None,
            notes: None,
            expected_amount: None,
            idempotency_key: Some("date-key".into()),
        };

        let first = create(&conn, request(None)).unwrap();
        conn.execute(
            "UPDATE payments SET payment_date=?1 WHERE id=?2",
            params!["2020-01-01", first.id.as_str()],
        )
        .unwrap();

        let replay = create(&conn, request(None)).unwrap();
        assert_eq!(replay.id, first.id);

        let replay_empty = create(&conn, request(Some(""))).unwrap();
        assert_eq!(replay_empty.id, first.id);

        let replay_whitespace = create(&conn, request(Some("   "))).unwrap();
        assert_eq!(replay_whitespace.id, first.id);

        let same_explicit_date = create(&conn, request(Some("2020-01-01"))).unwrap();
        assert_eq!(same_explicit_date.id, first.id);

        assert!(matches!(
            create(&conn, request(Some("2020-01-02"))),
            Err(AppError::ConflictError(_))
        ));
    }

    #[test]
    fn rejects_stale_expected_amount() {
        let conn = test_db();
        let (member_id, plan_id) = setup(&conn);
        let start = parse_date(&today_iso()).unwrap() + Duration::days(30);
        let end = start + Duration::days(9);
        let request = CreateCustomPaymentRequest {
            member_id,
            membership_plan_id: plan_id,
            from_date: start.format("%Y-%m-%d").to_string(),
            to_date: end.format("%Y-%m-%d").to_string(),
            payment_method: "Cash".into(),
            payment_date: None,
            payment_month: None,
            notes: None,
            expected_amount: Some(999),
            idempotency_key: Some("stale-fee".into()),
        };
        assert!(matches!(
            create(&conn, request),
            Err(AppError::ConflictError(_))
        ));
    }

    #[test]
    fn voiding_custom_payment_removes_custom_bill_and_frees_dates() {
        let conn = test_db();
        let (member_id, plan_id) = setup(&conn);
        let start = parse_date(&today_iso()).unwrap() + Duration::days(30);
        let end = start + Duration::days(9);
        let from_str = start.format("%Y-%m-%d").to_string();
        let to_str = end.format("%Y-%m-%d").to_string();

        let first = create(
            &conn,
            CreateCustomPaymentRequest {
                member_id: member_id.clone(),
                membership_plan_id: plan_id.clone(),
                from_date: from_str.clone(),
                to_date: to_str.clone(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("custom-void-1".into()),
            },
        )
        .unwrap();

        payment_service::void_payment(&conn, &first.id, "wrong dates").unwrap();

        let bills = billing_repository::list_member_bills(&conn, &member_id).unwrap();
        assert!(
            !bills.iter().any(|b| b.coverage_kind == "custom"),
            "voided custom bill should be removed"
        );

        let rebooked = create(
            &conn,
            CreateCustomPaymentRequest {
                member_id,
                membership_plan_id: plan_id,
                from_date: from_str,
                to_date: to_str,
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("custom-void-2".into()),
            },
        )
        .unwrap();
        assert_ne!(rebooked.id, first.id);
    }

    #[test]
    fn replacing_unpaid_cycle_rebuilds_subsequent_cycles_without_gap() {
        let conn = test_db();
        let now = now_iso8601();
        let today = parse_date(&today_iso()).unwrap();
        let start = today - Duration::days(45);
        let start_str = start.format("%Y-%m-%d").to_string();

        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, is_active, created_at, updated_at) \
             VALUES ('plan-1', 'Monthly', 30, 3000, 1, ?1, ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES ('m-shift', 'GYM-000010', 'Shift Member', 0, ?1, ?1)",
            params![now],
        )
        .unwrap();
        billing_service::create_membership_for_plan(&conn, "m-shift", "plan-1", &start_str, None)
            .unwrap();

        let initial_bills = billing_repository::list_member_bills(&conn, "m-shift").unwrap();
        assert_eq!(initial_bills.len(), 2);
        let old_second_start = initial_bills[1].period_start.clone();

        // Replace the first 30-day cycle with a 15-day custom window.
        let custom_end = start + Duration::days(14);
        create(
            &conn,
            CreateCustomPaymentRequest {
                member_id: "m-shift".into(),
                membership_plan_id: "plan-1".into(),
                from_date: start_str.clone(),
                to_date: custom_end.format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("shift-custom-1".into()),
            },
        )
        .unwrap();

        let summary = billing_service::get_billing_summary(&conn, "m-shift").unwrap();
        assert!(
            !summary.bills.iter().any(|b| b.period_start == old_second_start),
            "stale subsequent unpaid cycle should be rebuilt"
        );
        assert_eq!(summary.bills[0].period_start, start_str);
        assert_eq!(
            summary.bills[0].period_end,
            custom_end.format("%Y-%m-%d").to_string()
        );
        assert_eq!(summary.bills[0].status, "PAID");

        let expected_next_start = (custom_end + Duration::days(1)).format("%Y-%m-%d").to_string();
        let expected_next_end = (custom_end + Duration::days(30)).format("%Y-%m-%d").to_string();
        assert_eq!(summary.bills[1].period_start, expected_next_start);
        assert_eq!(summary.bills[1].period_end, expected_next_end);
        assert_eq!(summary.bills[1].expected_amount, 3000);
        for pair in summary.bills.windows(2) {
            let prev_end = parse_date(&pair[0].period_end).unwrap();
            let next_start = parse_date(&pair[1].period_start).unwrap();
            assert_eq!(prev_end + Duration::days(1), next_start);
        }
    }

    #[test]
    fn voiding_custom_payment_restores_replaced_unpaid_cycle() {
        let conn = test_db();
        let now = now_iso8601();
        let today = parse_date(&today_iso()).unwrap();
        let start = today - Duration::days(45);
        let start_str = start.format("%Y-%m-%d").to_string();

        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, is_active, created_at, updated_at) \
             VALUES ('plan-1', 'Monthly', 30, 3000, 1, ?1, ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES ('m-void', 'GYM-000011', 'Void Restore Member', 0, ?1, ?1)",
            params![now],
        )
        .unwrap();
        billing_service::create_membership_for_plan(&conn, "m-void", "plan-1", &start_str, None)
            .unwrap();

        let bills = billing_repository::list_member_bills(&conn, "m-void").unwrap();
        assert_eq!(bills.len(), 2);
        let first = &bills[0];
        let second = &bills[1];

        // Pay the first cycle; leave the second cycle unpaid.
        payment_service::create_payment(
            &conn,
            crate::dto::payment::CreatePaymentRequest {
                member_id: "m-void".into(),
                membership_plan_id: "plan-1".into(),
                amount: first.expected_amount,
                payment_method: "Cash".into(),
                payment_date: today_iso(),
                payment_month: None,
                description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("void-restore-first".into()),
                discounts: None,
                bill_ids: Some(vec![first.id.clone()]),
            },
        )
        .unwrap();

        // Replace the second unpaid cycle with a shorter custom window (so a shifted cycle also generates).
        let second_start = parse_date(&second.period_start).unwrap();
        let custom_end = second_start + Duration::days(9);
        let custom_payment = create(
            &conn,
            CreateCustomPaymentRequest {
                member_id: "m-void".into(),
                membership_plan_id: "plan-1".into(),
                from_date: second.period_start.clone(),
                to_date: custom_end.format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("void-restore-custom".into()),
            },
        )
        .unwrap();

        // Void the custom payment and verify the original unpaid cycle is restored immediately.
        payment_service::void_payment(&conn, &custom_payment.id, "wrong adjustment").unwrap();

        let restored_bills = billing_repository::list_member_bills(&conn, "m-void").unwrap();
        assert!(!restored_bills.iter().any(|b| b.coverage_kind == "custom"));
        assert_eq!(restored_bills.len(), 2);
        assert_eq!(restored_bills[1].period_start, second.period_start);
        assert_eq!(restored_bills[1].period_end, second.period_end);
        assert_eq!(restored_bills[1].paid_amount, 0);
        assert_eq!(restored_bills[1].expected_amount, 3000);
    }

    #[test]
    fn voiding_custom_payment_on_closed_membership_restores_replaced_cycle() {
        let conn = test_db();
        let now = now_iso8601();
        let today = parse_date(&today_iso()).unwrap();
        let start = today - Duration::days(45);
        let start_str = start.format("%Y-%m-%d").to_string();

        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, is_active, created_at, updated_at) \
             VALUES ('plan-1', 'Monthly', 30, 3000, 1, ?1, ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES ('m-closed', 'GYM-000012', 'Closed Void Member', 0, ?1, ?1)",
            params![now],
        )
        .unwrap();
        billing_service::create_membership_for_plan(&conn, "m-closed", "plan-1", &start_str, None)
            .unwrap();

        let bills = billing_repository::list_member_bills(&conn, "m-closed").unwrap();
        assert_eq!(bills.len(), 2);
        let first = &bills[0];
        let second = &bills[1];

        payment_service::create_payment(
            &conn,
            crate::dto::payment::CreatePaymentRequest {
                member_id: "m-closed".into(),
                membership_plan_id: "plan-1".into(),
                amount: first.expected_amount,
                payment_method: "Cash".into(),
                payment_date: today_iso(),
                payment_month: None,
                description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("closed-void-first".into()),
                discounts: None,
                bill_ids: Some(vec![first.id.clone()]),
            },
        )
        .unwrap();

        let second_start = parse_date(&second.period_start).unwrap();
        let custom_end = second_start + Duration::days(9);
        let custom_payment = create(
            &conn,
            CreateCustomPaymentRequest {
                member_id: "m-closed".into(),
                membership_plan_id: "plan-1".into(),
                from_date: second.period_start.clone(),
                to_date: custom_end.format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("closed-void-custom".into()),
            },
        )
        .unwrap();

        // Close the membership before voiding the custom payment.
        billing_service::end_active_membership(&conn, "m-closed", "terminated", &today_iso())
            .unwrap();

        payment_service::void_payment(&conn, &custom_payment.id, "closed membership void").unwrap();

        let restored_bills = billing_repository::list_member_bills(&conn, "m-closed").unwrap();
        assert!(!restored_bills.iter().any(|b| b.coverage_kind == "custom"));
        assert_eq!(restored_bills.len(), 2);
        assert_eq!(restored_bills[1].period_start, second.period_start);
        assert_eq!(restored_bills[1].period_end, second.period_end);
        assert_eq!(restored_bills[1].paid_amount, 0);
        assert_eq!(restored_bills[1].expected_amount, 3000);
    }
}
