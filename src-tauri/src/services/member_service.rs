use chrono::{Duration, NaiveDate, Utc};
use rusqlite::Connection;

use crate::dto::member::{
    CreateMemberRequest, MemberResponse, MembershipInfo, UpdateMemberRequest,
};
use crate::errors::AppError;
use crate::models::Member;
use crate::repositories::{member_repository, membership_plan_repository};
use crate::utils::dates::now_iso8601;

fn normalize_admission_fee(value: Option<i64>) -> Result<Option<i64>, AppError> {
    match value {
        Some(v) if v < 0 => Err(AppError::ValidationError(
            "Admission fee cannot be negative".into(),
        )),
        Some(0) | None => Ok(None),
        Some(v) => Ok(Some(v)),
    }
}

pub fn create_member(
    conn: &Connection,
    request: CreateMemberRequest,
) -> Result<MemberResponse, AppError> {
    let full_name = crate::utils::formatting::capitalize_name(&request.full_name);
    if full_name.is_empty() {
        return Err(AppError::ValidationError("Member name is required".into()));
    }

    if let Some(ref phone) = request.phone {
        if !phone.trim().is_empty() && phone.trim().len() < 10 {
            return Err(AppError::ValidationError(
                "Phone number must be at least 10 digits".into(),
            ));
        }
    }

    if let Some(ref plan_id) = request.membership_plan_id {
        let plan = membership_plan_repository::get_by_id(conn, plan_id)?.ok_or_else(|| {
            AppError::NotFoundError(format!("Membership plan '{}' not found", plan_id))
        })?;
        if !plan.is_active {
            return Err(AppError::ValidationError(
                "Cannot assign an inactive membership plan".into(),
            ));
        }
    }

    let now = now_iso8601();
    let member_number = member_repository::next_member_number(conn)?;

    let member = Member {
        id: uuid::Uuid::new_v4().to_string(),
        member_number,
        full_name,
        father_name: request
            .father_name
            .map(|v| crate::utils::formatting::capitalize_name(&v))
            .filter(|v| !v.is_empty()),
        phone: request
            .phone
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty()),
        cnic: request
            .cnic
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty()),
        address: request
            .address
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty()),
        date_of_birth: request.date_of_birth,
        gender: request.gender,
        blood_group: normalize_blood_group(request.blood_group)?,
        photo_path: None,
        notes: request
            .notes
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty()),
        admission_fee: normalize_admission_fee(request.admission_fee)?,
        admission_date: Some(default_admission_date(request.admission_date.as_deref())?),
        membership_plan_id: request.membership_plan_id,
        is_archived: false,
        created_at: now.clone(),
        updated_at: now,
    };

    let tx = conn.unchecked_transaction()?;
    member_repository::create(&tx, &member)?;
    if let Some(ref plan_id) = member.membership_plan_id {
        let today = crate::utils::dates::today_iso();
        let start_date = member
            .admission_date
            .as_deref()
            .filter(|d| *d <= today.as_str())
            .unwrap_or(today.as_str());
        crate::services::billing_service::create_membership_for_plan(
            &tx,
            &member.id,
            plan_id,
            start_date,
            request.monthly_fee,
        )?;
    }
    tx.commit()?;
    log::info!(
        "Created member: {} ({})",
        member.full_name,
        member.member_number
    );

    let membership = get_membership_info(conn, &member.id)?;
    Ok(MemberResponse::from_member(member, membership))
}

pub fn get_member(conn: &Connection, id: &str) -> Result<MemberResponse, AppError> {
    let member = member_repository::get_operational_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Member '{}' not found", id)))?;
    let membership = get_membership_info(conn, &member.id)?;
    Ok(MemberResponse::from_member(member, membership))
}

pub fn list_members(
    conn: &Connection,
    search: &str,
    status_filter: Option<&str>,
    include_archived: bool,
) -> Result<Vec<MemberResponse>, AppError> {
    let members = member_repository::list(conn, search, include_archived)?;

    let mut responses: Vec<MemberResponse> = Vec::with_capacity(members.len());
    for member in members {
        let membership = get_membership_info(conn, &member.id)?;

        if let Some(filter) = status_filter {
            let is_paid = membership.outstanding_balance <= 0;
            match filter {
                "paid" if !is_paid => continue,
                "unpaid" if is_paid => continue,
                "active" if membership.status.as_deref() != Some("active") => continue,
                "expiring" if membership.status.as_deref() != Some("expiring") => continue,
                "expired" if membership.status.as_deref() != Some("expired") => continue,
                "none" if membership.status.is_some() => continue,
                _ => {}
            }
        }

        responses.push(MemberResponse::from_member(member, membership));
    }

    Ok(responses)
}

pub fn update_member(
    conn: &Connection,
    id: &str,
    request: UpdateMemberRequest,
) -> Result<MemberResponse, AppError> {
    let mut member = member_repository::get_operational_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Member '{}' not found", id)))?;

    let full_name = crate::utils::formatting::capitalize_name(&request.full_name);
    if full_name.is_empty() {
        return Err(AppError::ValidationError("Member name is required".into()));
    }

    if let Some(ref phone) = request.phone {
        if !phone.trim().is_empty() && phone.trim().len() < 10 {
            return Err(AppError::ValidationError(
                "Phone number must be at least 10 digits".into(),
            ));
        }
    }

    member.full_name = full_name;
    member.father_name = request
        .father_name
        .map(|v| crate::utils::formatting::capitalize_name(&v))
        .filter(|v| !v.is_empty());
    member.phone = request
        .phone
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    member.cnic = request
        .cnic
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    member.address = request
        .address
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    member.date_of_birth = request.date_of_birth;
    member.gender = request.gender;
    member.blood_group = normalize_blood_group(request.blood_group)?;
    member.notes = request
        .notes
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    // Omitting admission_fee on update preserves any existing fee so unrelated edits succeed;
    // explicitly changing or clearing a collected fee is rejected.
    let next_admission_fee = match request.admission_fee {
        None => member.admission_fee,
        Some(_) => {
            let normalized = normalize_admission_fee(request.admission_fee)?;
            if member.admission_fee.is_some() && normalized != member.admission_fee {
                return Err(AppError::ValidationError(
                    "Collected admission fee cannot be changed after registration".into(),
                ));
            }
            normalized
        }
    };
    let next_admission_date = match request
        .admission_date
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Some(value) => Some(default_admission_date(Some(value))?),
        None => member.admission_date.clone(),
    };
    if member.admission_fee.is_some() && next_admission_date != member.admission_date {
        return Err(AppError::ValidationError(
            "Admission date cannot be changed after an admission fee has been collected".into(),
        ));
    }
    member.admission_fee = next_admission_fee;
    member.admission_date = next_admission_date;
    let old_plan_id = member.membership_plan_id.clone();
    member.membership_plan_id = request.membership_plan_id.clone();
    member.updated_at = now_iso8601();

    if let Some(ref plan_id) = member.membership_plan_id {
        let plan = membership_plan_repository::get_by_id(conn, plan_id)?.ok_or_else(|| {
            AppError::NotFoundError(format!("Membership plan '{}' not found", plan_id))
        })?;
        if !plan.is_active {
            return Err(AppError::ValidationError(
                "Cannot assign an inactive membership plan".into(),
            ));
        }
    }

    let tx = conn.unchecked_transaction()?;
    member_repository::update(&tx, &member)?;
    if old_plan_id != member.membership_plan_id {
        crate::services::billing_service::end_active_membership(
            &tx,
            id,
            "cancelled",
            &crate::utils::dates::today_iso(),
        )?;
        if let Some(ref plan_id) = member.membership_plan_id {
            let today = crate::utils::dates::today_iso();
            let has_history =
                crate::repositories::billing_repository::has_membership_history(&tx, id)?;
            let has_payments = member_repository::has_any_payments(&tx, id)?;
            let start_date = if !has_history && !has_payments {
                member
                    .admission_date
                    .as_deref()
                    .filter(|d| *d <= today.as_str())
                    .unwrap_or(today.as_str())
            } else {
                today.as_str()
            };
            crate::services::billing_service::create_membership_for_plan(
                &tx,
                id,
                plan_id,
                start_date,
                request.monthly_fee,
            )?;
        }
    } else if let Some(ref plan_id) = member.membership_plan_id {
        let open_m = crate::repositories::billing_repository::get_open_membership(&tx, id)?;
        match open_m {
            None => {
                if !member.is_archived {
                    let has_history =
                        crate::repositories::billing_repository::has_membership_history(&tx, id)?;
                    if !has_history {
                        let today = crate::utils::dates::today_iso();
                        let has_payments = member_repository::has_any_payments(&tx, id)?;
                        let adm_valid = member
                            .admission_date
                            .as_deref()
                            .and_then(|d| crate::utils::dates::parse_date(d).ok())
                            .and_then(|d| {
                                crate::utils::dates::parse_date(&today).ok().map(|t| (d, t))
                            })
                            .filter(|(d, t)| d <= t)
                            .map(|(d, _)| d.format("%Y-%m-%d").to_string());
                        let start_date = if !has_payments && adm_valid.is_some() {
                            adm_valid.as_deref().unwrap_or(today.as_str())
                        } else {
                            today.as_str()
                        };
                        crate::services::billing_service::create_membership_for_plan(
                            &tx,
                            id,
                            plan_id,
                            start_date,
                            request.monthly_fee,
                        )?;
                    }
                }
            }
            Some(mut membership) => {
                if let Some(fee) = request.monthly_fee {
                    if fee < 0 {
                        return Err(AppError::ValidationError(
                            "Monthly fee cannot be negative".into(),
                        ));
                    }
                    let now = now_iso8601();
                    if membership.agreed_fee != fee {
                        crate::repositories::billing_repository::set_membership_fee(
                            &tx, &membership.id, fee, &now,
                        )?;
                        crate::repositories::billing_repository::update_open_bill_expected(
                            &tx, &membership.id, fee, &now,
                        )?;
                        membership.agreed_fee = fee;
                    }
                }
                if let Some(ref adm) = member.admission_date {
                    let today = crate::utils::dates::today_iso();
                    if let (Ok(adm_date), Ok(bstart_date), Ok(today_date)) = (
                        crate::utils::dates::parse_date(adm),
                        crate::utils::dates::parse_date(&membership.billing_start_date),
                        crate::utils::dates::parse_date(&today),
                    ) {
                        if adm_date < bstart_date && adm_date <= today_date {
                            let other_memberships: i64 = tx.query_row(
                                "SELECT COUNT(*) FROM memberships WHERE member_id = ?1 AND id != ?2",
                                rusqlite::params![id, &membership.id],
                                |r| r.get(0),
                            )?;
                            let has_payments = member_repository::has_any_payments(&tx, id)?;
                            if other_memberships == 0 && !has_payments {
                                crate::services::billing_service::adjust_membership_start_date(
                                    &tx,
                                    &membership.id,
                                    &adm_date.format("%Y-%m-%d").to_string(),
                                )?;
                            }
                        }
                    }
                }
            }
        }
    }
    tx.commit()?;
    log::info!(
        "Updated member: {} ({})",
        member.full_name,
        member.member_number
    );

    let membership = get_membership_info(conn, &member.id)?;
    Ok(MemberResponse::from_member(member, membership))
}

fn default_admission_date(value: Option<&str>) -> Result<String, AppError> {
    let Some(trimmed) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(crate::utils::dates::today_iso());
    };
    if !is_iso_date(trimmed) {
        return Err(AppError::ValidationError(format!(
            "Invalid admission date '{trimmed}'"
        )));
    }
    Ok(trimmed.to_string())
}

fn is_iso_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
        && chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
}

fn normalize_blood_group(value: Option<String>) -> Result<Option<String>, AppError> {
    let value = value.map(|group| group.trim().to_uppercase());
    match value.as_deref() {
        None | Some("") => Ok(None),
        Some("A+" | "A-" | "B+" | "B-" | "AB+" | "AB-" | "O+" | "O-") => Ok(value),
        Some(_) => Err(AppError::ValidationError("Invalid blood group".into())),
    }
}

pub fn archive_member(conn: &Connection, id: &str) -> Result<MemberResponse, AppError> {
    let member = member_repository::get_operational_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Member '{}' not found", id)))?;

    let now = now_iso8601();
    let tx = conn.unchecked_transaction()?;
    member_repository::archive(&tx, id, &now)?;
    crate::services::billing_service::end_active_membership(
        &tx,
        id,
        "cancelled",
        &crate::utils::dates::today_iso(),
    )?;
    tx.commit()?;
    log::info!(
        "Archived member: {} ({})",
        member.full_name,
        member.member_number
    );

    let mut updated = member;
    updated.is_archived = true;
    updated.updated_at = now;
    let membership = get_membership_info(conn, &updated.id)?;
    Ok(MemberResponse::from_member(updated, membership))
}

pub fn unarchive_member(conn: &Connection, id: &str) -> Result<MemberResponse, AppError> {
    let member = member_repository::get_operational_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Member '{}' not found", id)))?;

    let now = now_iso8601();
    let tx = conn.unchecked_transaction()?;
    member_repository::unarchive(&tx, id, &now)?;
    if let Some(ref plan_id) = member.membership_plan_id {
        let plan = membership_plan_repository::get_by_id(&tx, plan_id)?
            .ok_or_else(|| AppError::NotFoundError("Assigned plan not found".into()))?;
        if plan.is_active {
            let monthly_fee = crate::repositories::billing_repository::get_latest_membership(
                &tx, id,
            )?
            .filter(|m| m.membership_plan_id == *plan_id)
            .filter(|m| m.ended_at.is_some())
            .map(|m| m.agreed_fee);
            crate::services::billing_service::create_membership_for_plan(
                &tx,
                id,
                plan_id,
                &crate::utils::dates::today_iso(),
                monthly_fee,
            )?;
        }
    }
    tx.commit()?;
    log::info!(
        "Reactivated member: {} ({})",
        member.full_name,
        member.member_number
    );

    let mut updated = member;
    updated.is_archived = false;
    updated.updated_at = now;
    let membership = get_membership_info(conn, &updated.id)?;
    Ok(MemberResponse::from_member(updated, membership))
}

pub fn permanently_delete_member(conn: &Connection, id: &str) -> Result<(), AppError> {
    let member = member_repository::get_operational_by_id(conn, id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Member '{}' not found", id)))?;
    if !member.is_archived {
        return Err(AppError::ValidationError(
            "Archive the member before deleting them permanently".into(),
        ));
    }

    let now = now_iso8601();
    let today = crate::utils::dates::today_iso();
    let tx = conn.unchecked_transaction()?;

    // Preserve paid amounts, allocations, payments and receipts. Only forgive
    // the unpaid portion so historical revenue and receipt reprints stay valid.
    tx.execute(
        "UPDATE monthly_membership_bills \
         SET expected_amount = paid_amount, status = 'PAID', updated_at = ?2 \
         WHERE member_id = ?1 AND expected_amount > paid_amount",
        rusqlite::params![id, now],
    )?;
    tx.execute(
        "UPDATE memberships \
         SET status = 'terminated', ended_at = COALESCE(ended_at, ?2), \
             status_changed_at = ?3, updated_at = ?3 \
         WHERE member_id = ?1",
        rusqlite::params![id, today, now],
    )?;
    member_repository::mark_permanently_deleted(&tx, id, &now)?;
    tx.commit()?;

    log::info!(
        "Permanently removed member from operational views: {} ({})",
        member.full_name,
        member.member_number
    );
    Ok(())
}

fn get_membership_info(conn: &Connection, member_id: &str) -> Result<MembershipInfo, AppError> {
    let billing = crate::services::billing_service::get_billing_summary(conn, member_id)?;
    let plan_name = billing.plan_name;
    let start_date = billing.enrollment_date;
    let expiry_date = billing.coverage_end;
    // Net balance: dues still owed minus any prepaid (advance) credit. A paid
    // ahead member therefore surfaces a negative balance here.
    let advance_credit =
        crate::services::billing_service::advance_credit(conn, member_id)?;
    let outstanding = billing.total_outstanding - advance_credit;
    let status = match billing.membership_status.as_deref() {
        Some("active") => compute_membership_status(expiry_date.as_deref())
            .or_else(|| Some("active".to_string())),
        other => other.map(str::to_string),
    };

    Ok(MembershipInfo {
        plan_name,
        start_date,
        expiry_date,
        status,
        monthly_fee: (billing.monthly_fee > 0).then_some(billing.monthly_fee),
        outstanding_balance: outstanding,
        days_since_last_payment: billing.days_since_last_payment,
        days_left: billing.days_left,
    })
}

pub(crate) fn compute_membership_status(expiry_date: Option<&str>) -> Option<String> {
    let expiry_str = expiry_date?;
    let today = Utc::now().date_naive();
    let expiry = NaiveDate::parse_from_str(expiry_str, "%Y-%m-%d").ok()?;

    if expiry < today {
        Some("expired".to_string())
    } else if expiry <= today + Duration::days(7) {
        Some("expiring".to_string())
    } else {
        Some("active".to_string())
    }
}

/// Derive the display status from the billing ledger's coverage end, falling
/// back to the stored membership status when the member has no coverage yet.
pub(crate) fn status_from_billing(
    coverage_end: Option<&str>,
    membership_status: Option<&str>,
) -> Option<String> {
    match membership_status {
        Some("active") => compute_membership_status(coverage_end)
            .or_else(|| Some("active".to_string())),
        Some(_) => Some("expired".to_string()),
        None => compute_membership_status(coverage_end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::migrations;
    use crate::dto::member::CreateMemberRequest;
    use crate::dto::payment::CreatePaymentRequest;
    use rusqlite::Connection;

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

    fn valid_request(name: &str) -> CreateMemberRequest {
        CreateMemberRequest {
            full_name: name.to_string(),
            father_name: None,
            phone: None,
            cnic: None,
            address: None,
            date_of_birth: None,
            gender: None,
            blood_group: None,
            notes: None,
            admission_date: None,
            admission_fee: None,
            membership_plan_id: None,
            monthly_fee: None,
        }
    }

    fn insert_active_plan(conn: &Connection, id: &str, name: &str) {
        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, description, is_active, created_at, updated_at) \
             VALUES (?1, ?2, 30, 2000, NULL, 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            rusqlite::params![id, name],
        )
        .unwrap();
    }

    fn insert_inactive_plan(conn: &Connection, id: &str, name: &str) {
        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, description, is_active, created_at, updated_at) \
             VALUES (?1, ?2, 30, 2000, NULL, 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            rusqlite::params![id, name],
        )
        .unwrap();
    }

    #[test]
    fn should_create_member_with_valid_data() {
        let conn = test_db();
        let result = create_member(&conn, valid_request("Ahmad Khan")).unwrap();
        assert_eq!(result.full_name, "Ahmad Khan");
        assert!(result.member_number.starts_with("GYM-"));
        assert!(!result.is_archived);
    }

    #[test]
    fn should_store_and_normalize_blood_group() {
        let conn = test_db();
        let result = create_member(
            &conn,
            CreateMemberRequest {
                blood_group: Some("  ab+  ".to_string()),
                ..valid_request("Ahmad Khan")
            },
        )
        .unwrap();

        assert_eq!(result.blood_group.as_deref(), Some("AB+"));
        let stored: Option<String> = conn
            .query_row(
                "SELECT blood_group FROM members WHERE id = ?1",
                [&result.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored.as_deref(), Some("AB+"));
    }

    #[test]
    fn should_reject_invalid_blood_group() {
        let conn = test_db();
        let result = create_member(
            &conn,
            CreateMemberRequest {
                blood_group: Some("X+".to_string()),
                ..valid_request("Ahmad Khan")
            },
        );

        assert!(matches!(result, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn should_create_member_with_initial_plan() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-1", "Monthly");

        let result = create_member(
            &conn,
            CreateMemberRequest {
                full_name: "Ahmad Khan".to_string(),
                membership_plan_id: Some("plan-1".to_string()),
                ..valid_request("Ahmad Khan")
            },
        )
        .unwrap();
        assert_eq!(result.membership_plan_id.as_deref(), Some("plan-1"));
    }

    #[test]
    fn should_reject_missing_plan() {
        let conn = test_db();
        let result = create_member(
            &conn,
            CreateMemberRequest {
                full_name: "Ahmad Khan".to_string(),
                membership_plan_id: Some("missing".to_string()),
                ..valid_request("Ahmad Khan")
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_inactive_plan() {
        let conn = test_db();
        insert_inactive_plan(&conn, "plan-inactive", "Old");

        let result = create_member(
            &conn,
            CreateMemberRequest {
                full_name: "Ahmad Khan".to_string(),
                membership_plan_id: Some("plan-inactive".to_string()),
                ..valid_request("Ahmad Khan")
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_empty_name() {
        let conn = test_db();
        let result = create_member(&conn, valid_request(""));
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_whitespace_only_name() {
        let conn = test_db();
        let result = create_member(&conn, valid_request("   "));
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_short_phone() {
        let conn = test_db();
        let result = create_member(
            &conn,
            CreateMemberRequest {
                full_name: "Test".to_string(),
                phone: Some("123".to_string()),
                ..valid_request("Test")
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn should_trim_name() {
        let conn = test_db();
        let result = create_member(&conn, valid_request("  Ahmad  ")).unwrap();
        assert_eq!(result.full_name, "Ahmad");
    }

    #[test]
    fn should_default_admission_date_to_today() {
        let conn = test_db();
        let expected = crate::utils::dates::today_iso();
        let result = create_member(&conn, valid_request("Ahmad")).unwrap();
        assert_eq!(result.admission_date.as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn should_reject_invalid_admission_date() {
        let conn = test_db();
        let result = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some("2026-02-30".to_string()),
            admission_fee: None,
                ..valid_request("Ahmad")
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_unpadded_admission_date() {
        let conn = test_db();
        for bad in ["2026-2-3", "2026-02-3", "2026-2-03"] {
            let result = create_member(
                &conn,
                CreateMemberRequest {
                    admission_date: Some(bad.to_string()),
            admission_fee: None,
                    ..valid_request("Ahmad")
                },
            );
            assert!(result.is_err(), "expected '{bad}' to be rejected");
        }
    }

    #[test]
    fn should_backfill_dues_from_admission_date() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-backfill", "Monthly Plan");
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(90))
            .format("%Y-%m-%d")
            .to_string();
        let result = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some(admission.clone()),
            admission_fee: None,
                membership_plan_id: Some("plan-backfill".to_string()),
                ..valid_request("Ahmad")
            },
        )
        .unwrap();

        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &result.id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.enrollment_date, admission);

        let bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &result.id).unwrap();
        assert_eq!(bills.len(), 4);
        assert_eq!(bills[0].period_start, admission);
        assert_eq!(
            bills.iter().map(|b| b.status.as_str()).collect::<Vec<_>>(),
            vec!["DUE", "DUE", "DUE", "CURRENT"]
        );
        assert_eq!(result.outstanding_balance, 8000);
    }

    #[test]
    fn should_backfill_dues_when_plan_assigned_via_update_member() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-update-assign", "Monthly Plan");
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(90))
            .format("%Y-%m-%d")
            .to_string();
        // Member created without a plan
        let created = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some(admission.clone()),
            admission_fee: None,
                membership_plan_id: None,
                ..valid_request("Bilal")
            },
        )
        .unwrap();

        // Later updated to assign a plan
        let updated = update_member(
            &conn,
            &created.id,
            UpdateMemberRequest {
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
            admission_fee: None,
                membership_plan_id: Some("plan-update-assign".to_string()),
                monthly_fee: None,
            },
        )
        .unwrap();

        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &updated.id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.enrollment_date, admission);
        assert_eq!(membership.billing_start_date, admission);

        let bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &updated.id).unwrap();
        assert_eq!(bills.len(), 4);
        assert_eq!(
            bills.iter().map(|b| b.status.as_str()).collect::<Vec<_>>(),
            vec!["DUE", "DUE", "DUE", "CURRENT"]
        );
        assert_eq!(updated.outstanding_balance, 8000);
    }

    #[test]
    fn should_backfill_dues_when_admission_date_changed_earlier_on_existing_membership() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-date-change", "Monthly Plan");
        let today = chrono::Local::now().date_naive().format("%Y-%m-%d").to_string();
        let earlier_admission = (chrono::Local::now().date_naive() - chrono::Duration::days(90))
            .format("%Y-%m-%d")
            .to_string();

        // Member created with today as admission date
        let created = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some(today),
            admission_fee: None,
                membership_plan_id: Some("plan-date-change".to_string()),
                ..valid_request("Bilal")
            },
        )
        .unwrap();
        assert_eq!(created.outstanding_balance, 2000);

        // Later updated to change admission date to 90 days ago
        let updated = update_member(
            &conn,
            &created.id,
            UpdateMemberRequest {
                full_name: "Bilal".to_string(),
                father_name: None,
                phone: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                gender: None,
                blood_group: None,
                notes: None,
                admission_date: Some(earlier_admission.clone()),
            admission_fee: None,
                membership_plan_id: Some("plan-date-change".to_string()),
                monthly_fee: None,
            },
        )
        .unwrap();

        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &updated.id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.billing_start_date, earlier_admission);

        let bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &updated.id).unwrap();
        assert_eq!(bills.len(), 4);
        assert_eq!(
            bills.iter().map(|b| b.status.as_str()).collect::<Vec<_>>(),
            vec!["DUE", "DUE", "DUE", "CURRENT"]
        );
        assert_eq!(updated.outstanding_balance, 8000);
    }

    #[test]
    fn should_use_custom_monthly_fee_for_bills() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-custom-fee", "Monthly Plan");
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(90))
            .format("%Y-%m-%d")
            .to_string();
        let result = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some(admission.clone()),
            admission_fee: None,
                membership_plan_id: Some("plan-custom-fee".to_string()),
                monthly_fee: Some(800),
                ..valid_request("Ahmad")
            },
        )
        .unwrap();

        assert_eq!(result.monthly_fee, Some(800));

        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &result.id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.agreed_fee, 800);

        let bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &result.id).unwrap();
        assert_eq!(bills.len(), 4);
        assert!(bills.iter().all(|b| b.expected_amount == 800));
        assert_eq!(result.outstanding_balance, 3200);
    }

    #[test]
    fn should_default_to_plan_price_without_custom_fee() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-default-fee", "Monthly Plan");
        let result = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some("2020-01-01".to_string()),
            admission_fee: None,
                membership_plan_id: Some("plan-default-fee".to_string()),
                ..valid_request("Ahmad")
            },
        )
        .unwrap();

        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &result.id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.agreed_fee, 2000);
        assert_eq!(result.monthly_fee, Some(2000));
    }

    #[test]
    fn should_update_monthly_fee_on_open_membership_without_plan_change() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-fee-update", "Monthly Plan");
        let admission = (chrono::Local::now().date_naive() - chrono::Duration::days(60))
            .format("%Y-%m-%d")
            .to_string();
        let created = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some(admission),
            admission_fee: None,
                membership_plan_id: Some("plan-fee-update".to_string()),
                monthly_fee: Some(800),
                ..valid_request("Ahmad")
            },
        )
        .unwrap();
        assert_eq!(created.monthly_fee, Some(800));

        // A partial cash payment settles part of the oldest bill, making it
        // PARTIALLY_PAID and therefore ineligible for repricing.
        crate::services::payment_service::create_payment(
            &conn,
            crate::dto::payment::CreatePaymentRequest {
                member_id: created.id.clone(),
                membership_plan_id: "plan-fee-update".to_string(),
                amount: 500,
                payment_method: "Cash".to_string(),
                payment_date: crate::utils::dates::today_iso(),
                payment_month: None,
                description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("fee-update-partial".to_string()),
                discounts: None,
                bill_ids: None,
            },
        )
        .unwrap();

        let updated = update_member(
            &conn,
            &created.id,
            UpdateMemberRequest {
                full_name: "Ahmad".to_string(),
                father_name: None,
                phone: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                gender: None,
                blood_group: None,
                notes: None,
                admission_date: None,
            admission_fee: None,
                membership_plan_id: Some("plan-fee-update".to_string()),
                monthly_fee: Some(1200),
            },
        )
        .unwrap();
        assert_eq!(updated.monthly_fee, Some(1200));

        // The open membership fee is updated, but only untouched bills (no cash,
        // no discount) are repriced; the partially-paid bill keeps the old rate.
        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &created.id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.agreed_fee, 1200);
        let bills =
            crate::repositories::billing_repository::list_member_bills(&conn, &created.id)
                .unwrap();
        assert_eq!(bills.len(), 3);
        assert_eq!(bills[0].status, "PARTIALLY_PAID");
        assert_eq!(bills[0].expected_amount, 800);
        assert_eq!(bills[0].paid_amount, 500);
        assert!(bills[1..].iter().all(|b| b.expected_amount == 1200));
    }

    #[test]
    fn should_reuse_agreed_fee_when_reactivating_on_same_plan() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-reactivate", "Monthly Plan");
        let created = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some("2026-01-01".to_string()),
            admission_fee: None,
                membership_plan_id: Some("plan-reactivate".to_string()),
                monthly_fee: Some(800),
                ..valid_request("Ahmad")
            },
        )
        .unwrap();
        assert_eq!(created.monthly_fee, Some(800));

        archive_member(&conn, &created.id).unwrap();
        let reactivated = unarchive_member(&conn, &created.id).unwrap();
        assert!(!reactivated.is_archived);
        // The prior membership's agreed fee (800), not the plan price (2000).
        assert_eq!(reactivated.monthly_fee, Some(800));

        let membership =
            crate::repositories::billing_repository::get_open_membership(&conn, &created.id)
                .unwrap()
                .expect("open membership");
        assert_eq!(membership.agreed_fee, 800);
    }

    #[test]
    fn should_reject_negative_monthly_fee() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-neg-fee", "Monthly Plan");
        let result = create_member(
            &conn,
            CreateMemberRequest {
                membership_plan_id: Some("plan-neg-fee".to_string()),
                monthly_fee: Some(-1),
                ..valid_request("Ahmad")
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn should_reject_invalid_admission_date_on_update() {
        let conn = test_db();
        let created = create_member(&conn, valid_request("Ahmad")).unwrap();
        let result = update_member(
            &conn,
            &created.id,
            UpdateMemberRequest {
                full_name: "Ahmad".to_string(),
                father_name: None,
                phone: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                gender: None,
                blood_group: None,
                notes: None,
                admission_date: Some("2026-02-30".to_string()),
            admission_fee: None,
                membership_plan_id: None,
                monthly_fee: None,
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn should_use_provided_admission_date() {
        let conn = test_db();
        let result = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some("2025-01-15".to_string()),
            admission_fee: None,
                ..valid_request("Ahmad")
            },
        )
        .unwrap();
        assert_eq!(result.admission_date.as_deref(), Some("2025-01-15"));
    }

    #[test]
    fn should_update_admission_date() {
        let conn = test_db();
        let created = create_member(
            &conn,
            CreateMemberRequest {
                admission_date: Some("2025-01-15".to_string()),
            admission_fee: None,
                ..valid_request("Ahmad")
            },
        )
        .unwrap();
        let updated = update_member(
            &conn,
            &created.id,
            UpdateMemberRequest {
                full_name: "Ahmad".to_string(),
                father_name: None,
                phone: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                gender: None,
                blood_group: None,
                notes: None,
                admission_date: Some("2026-02-20".to_string()),
            admission_fee: None,
                membership_plan_id: None,
                monthly_fee: None,
            },
        )
        .unwrap();
        assert_eq!(updated.admission_date.as_deref(), Some("2026-02-20"));
    }

    #[test]
    fn should_get_member() {
        let conn = test_db();
        let created = create_member(&conn, valid_request("Ahmad")).unwrap();
        let fetched = get_member(&conn, &created.id).unwrap();
        assert_eq!(fetched.id, created.id);
    }

    #[test]
    fn should_list_members() {
        let conn = test_db();
        create_member(&conn, valid_request("Ahmad")).unwrap();
        create_member(&conn, valid_request("Hamza")).unwrap();

        let members = list_members(&conn, "", None, false).unwrap();
        assert_eq!(members.len(), 2);
    }

    #[test]
    fn should_search_by_name() {
        let conn = test_db();
        create_member(&conn, valid_request("Ahmad Khan")).unwrap();
        create_member(&conn, valid_request("Hamza Ali")).unwrap();

        let results = list_members(&conn, "ahmad", None, false).unwrap();
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn should_update_member() {
        let conn = test_db();
        let created = create_member(&conn, valid_request("Old Name")).unwrap();
        let updated = update_member(
            &conn,
            &created.id,
            UpdateMemberRequest {
                full_name: "New Name".to_string(),
                father_name: None,
                phone: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                gender: None,
                blood_group: None,
                notes: None,
                admission_date: None,
            admission_fee: None,
                membership_plan_id: None,
                monthly_fee: None,
            },
        )
        .unwrap();
        assert_eq!(updated.full_name, "New Name");
    }

    #[test]
    fn should_archive_member() {
        let conn = test_db();
        let created = create_member(&conn, valid_request("To Archive")).unwrap();
        let archived = archive_member(&conn, &created.id).unwrap();
        assert!(archived.is_archived);

        let active = list_members(&conn, "", None, false).unwrap();
        assert_eq!(active.len(), 0);
    }

    #[test]
    fn permanently_deleted_member_keeps_payment_history_and_clears_dues() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-delete", "Monthly Delete Test");
        let created = create_member(
            &conn,
            CreateMemberRequest {
                membership_plan_id: Some("plan-delete".to_string()),
                ..valid_request("Historical Member")
            },
        )
        .unwrap();
        let payment = crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: created.id.clone(),
                membership_plan_id: "plan-delete".to_string(),
                amount: 500,
                payment_method: "Cash".to_string(),
                payment_date: crate::utils::dates::today_iso(),
                payment_month: None, description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("delete-history-test".to_string()),
                discounts: None,
                bill_ids: None,
            },
        )
        .unwrap();

        let revenue_before: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM payments WHERE is_voided = 0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let receipt_count_before: i64 = conn
            .query_row("SELECT COUNT(*) FROM receipts", [], |row| row.get(0))
            .unwrap();
        let allocation_count_before: i64 = conn
            .query_row("SELECT COUNT(*) FROM payment_allocations", [], |row| {
                row.get(0)
            })
            .unwrap();

        archive_member(&conn, &created.id).unwrap();
        assert!(
            get_membership_info(&conn, &created.id)
                .unwrap()
                .outstanding_balance
                > 0
        );

        permanently_delete_member(&conn, &created.id).unwrap();

        assert!(get_member(&conn, &created.id).is_err());
        assert!(list_members(&conn, "", None, true).unwrap().is_empty());
        assert_eq!(
            get_membership_info(&conn, &created.id)
                .unwrap()
                .outstanding_balance,
            0
        );
        let historical = crate::services::payment_service::get_payment(&conn, &payment.id).unwrap();
        assert_eq!(historical.member_name.as_deref(), Some("Historical Member"));
        assert!(
            crate::services::receipt_service::get_receipt_by_payment_id(&conn, &payment.id).is_ok()
        );
        let revenue_after: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM payments WHERE is_voided = 0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let receipt_count_after: i64 = conn
            .query_row("SELECT COUNT(*) FROM receipts", [], |row| row.get(0))
            .unwrap();
        let allocation_count_after: i64 = conn
            .query_row("SELECT COUNT(*) FROM payment_allocations", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(revenue_after, revenue_before);
        assert_eq!(receipt_count_after, receipt_count_before);
        assert_eq!(allocation_count_after, allocation_count_before);
    }

    #[test]
    fn permanently_deleting_active_member_is_rejected() {
        let conn = test_db();
        let created = create_member(&conn, valid_request("Active Member")).unwrap();

        let result = permanently_delete_member(&conn, &created.id);

        assert!(matches!(result, Err(AppError::ValidationError(_))));
        assert!(get_member(&conn, &created.id).is_ok());
    }

    #[test]
    fn member_balance_includes_advance_credit_as_negative() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-credit", "Monthly");
        let created = create_member(
            &conn,
            CreateMemberRequest {
                membership_plan_id: Some("plan-credit".to_string()),
                ..valid_request("Ahead Member")
            },
        )
        .unwrap();

        // Upcoming periods may only be prepaid once the current one is settled.
        crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: created.id.clone(),
                membership_plan_id: "plan-credit".to_string(),
                amount: 2000,
                payment_method: "Cash".to_string(),
                payment_date: crate::utils::dates::today_iso(),
                payment_month: None, description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("credit-current".to_string()),
                discounts: None,
                bill_ids: None,
            },
        )
        .unwrap();

        crate::services::advance_payment_service::create(
            &conn,
            crate::dto::advance_payment::CreateAdvancePaymentRequest {
                member_id: created.id.clone(),
                period_count: 3,
                payment_method: "Cash".to_string(),
                payment_date: None,
                payment_month: None,
                note: None,
                idempotency_key: Some("credit-adv".to_string()),
            },
        )
        .unwrap();

        let listed = list_members(&conn, "", None, false).unwrap();
        assert_eq!(listed.len(), 1);
        // Dues are cleared and three future periods are prepaid: -3 x 2000.
        assert_eq!(listed[0].outstanding_balance, -6000);
        assert!(listed[0].is_paid);
    }

    #[test]
    fn should_compute_active_status() {
        let status = compute_membership_status(Some("2099-12-31"));
        assert_eq!(status.as_deref(), Some("active"));
    }

    #[test]
    fn should_compute_expired_status() {
        let status = compute_membership_status(Some("2020-01-01"));
        assert_eq!(status.as_deref(), Some("expired"));
    }

    #[test]
    fn should_compute_expiring_status() {
        let today = Utc::now().date_naive();
        let in_5_days = (today + Duration::days(5)).format("%Y-%m-%d").to_string();
        let status = compute_membership_status(Some(&in_5_days));
        assert_eq!(status.as_deref(), Some("expiring"));
    }

    #[test]
    fn should_return_none_status_when_no_expiry() {
        let status = compute_membership_status(None);
        assert!(status.is_none());
    }

    #[test]
    fn should_not_create_membership_on_update_when_archived() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-archived", "Monthly");
        let created = create_member(
            &conn,
            CreateMemberRequest {
                membership_plan_id: Some("plan-archived".to_string()),
                ..valid_request("Archived Member")
            },
        )
        .unwrap();

        archive_member(&conn, &created.id).unwrap();

        let open_m_before =
            crate::repositories::billing_repository::get_open_membership(&conn, &created.id)
                .unwrap();
        assert!(open_m_before.is_none());

        update_member(
            &conn,
            &created.id,
            UpdateMemberRequest {
                full_name: "Archived Member Updated".into(),
                phone: Some("03001234567".into()),
                father_name: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                admission_date: None,
            admission_fee: None,
                gender: None,
                blood_group: None,
                notes: None,
                membership_plan_id: Some("plan-archived".to_string()),
                monthly_fee: None,
            },
        )
        .unwrap();

        let open_m_after =
            crate::repositories::billing_repository::get_open_membership(&conn, &created.id)
                .unwrap();
        assert!(open_m_after.is_none());
    }

    #[test]
    fn should_not_re_enroll_member_with_history_on_update() {
        let conn = test_db();
        insert_active_plan(&conn, "plan-hist", "Monthly");
        let created = create_member(
            &conn,
            CreateMemberRequest {
                membership_plan_id: Some("plan-hist".to_string()),
                ..valid_request("History Member")
            },
        )
        .unwrap();

        // End the active membership intentionally
        crate::services::billing_service::end_active_membership(
            &conn,
            &created.id,
            "cancelled",
            &crate::utils::dates::today_iso(),
        )
        .unwrap();

        let open_m =
            crate::repositories::billing_repository::get_open_membership(&conn, &created.id)
                .unwrap();
        assert!(open_m.is_none());
        assert!(crate::repositories::billing_repository::has_membership_history(&conn, &created.id).unwrap());

        // Update member without changing the plan
        update_member(
            &conn,
            &created.id,
            UpdateMemberRequest {
                full_name: "History Member Renamed".into(),
                phone: Some("03001234567".into()),
                father_name: None,
                cnic: None,
                address: None,
                date_of_birth: None,
                admission_date: None,
            admission_fee: None,
                gender: None,
                blood_group: None,
                notes: None,
                membership_plan_id: Some("plan-hist".to_string()),
                monthly_fee: None,
            },
        )
        .unwrap();

        // Should still have no open membership
        let open_m_after =
            crate::repositories::billing_repository::get_open_membership(&conn, &created.id)
                .unwrap();
        assert!(open_m_after.is_none());
    }

    #[test]
    fn should_store_optional_admission_fee_independently_of_monthly_fee() {
        let conn = test_db();
        let plan_id = "plan-adm-test".to_string();
        insert_active_plan(&conn, &plan_id, "Monthly");

        let mut req = valid_request("New Admission Member");
        req.membership_plan_id = Some(plan_id.clone());
        req.monthly_fee = Some(2000);
        req.admission_fee = Some(1500);
        let created = create_member(&conn, req).unwrap();

        assert_eq!(created.admission_fee, Some(1500));
        assert_eq!(created.monthly_fee, Some(2000));
        // Admission fee has nothing to do with monthly bills / outstanding dues.
        assert_eq!(created.outstanding_balance, 2000);

        // Zero admission fee normalizes to None; negative is rejected.
        let mut zero_req = valid_request("No Fee Member");
        zero_req.admission_fee = Some(0);
        let zero_member = create_member(&conn, zero_req).unwrap();
        assert_eq!(zero_member.admission_fee, None);

        let mut neg_req = valid_request("Negative Fee");
        neg_req.admission_fee = Some(-100);
        assert!(matches!(
            create_member(&conn, neg_req),
            Err(AppError::ValidationError(_))
        ));
    }
}
