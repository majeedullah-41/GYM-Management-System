use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::Connection;

use crate::dto::advance_payment::AdvancePeriod;
use crate::dto::billing::{MembershipBillingSummary, MonthlyBillResponse};
use crate::errors::AppError;
use crate::models::{Membership, MonthlyBill};
use crate::repositories::{billing_repository, member_repository, membership_plan_repository};
use crate::utils::dates::{now_iso8601, today_iso};

pub fn parse_date(value: &str) -> Result<NaiveDate, AppError> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| AppError::ValidationError(format!("Invalid date '{value}'")))
}

pub fn cycle_key(date: NaiveDate) -> String {
    format!("{:04}{:03}", date.year(), date.ordinal())
}

pub fn create_membership_for_plan(
    conn: &Connection,
    member_id: &str,
    plan_id: &str,
    enrollment_date: &str,
    monthly_fee: Option<i64>,
) -> Result<Membership, AppError> {
    let plan = membership_plan_repository::get_by_id(conn, plan_id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Plan '{plan_id}' not found")))?;
    if !plan.is_active {
        return Err(AppError::ValidationError(
            "Cannot enroll in an inactive plan".into(),
        ));
    }
    if let Some(fee) = monthly_fee {
        if fee < 0 {
            return Err(AppError::ValidationError(
                "Monthly fee cannot be negative".into(),
            ));
        }
    }
    let date = parse_date(enrollment_date)?;
    let now = now_iso8601();
    let membership = Membership {
        id: uuid::Uuid::new_v4().to_string(),
        member_id: member_id.to_string(),
        membership_plan_id: plan_id.to_string(),
        enrollment_date: enrollment_date.to_string(),
        billing_start_date: date.format("%Y-%m-%d").to_string(),
        agreed_fee: monthly_fee.unwrap_or(plan.price),
        billing_cycle_days: plan.duration_days,
        status: "active".into(),
        status_changed_at: enrollment_date.into(),
        ended_at: None,
        created_at: now.clone(),
        updated_at: now,
    };
    billing_repository::create_membership(conn, &membership)?;
    ensure_monthly_billing_generated(conn, member_id)?;
    Ok(membership)
}

pub fn adjust_membership_start_date(
    conn: &Connection,
    membership_id: &str,
    new_start_date: &str,
) -> Result<(), AppError> {
    let parsed_date = parse_date(new_start_date)?;
    let normalized_start = parsed_date.format("%Y-%m-%d").to_string();

    let member_id: String = conn.query_row(
        "SELECT member_id FROM memberships WHERE id = ?1",
        rusqlite::params![membership_id],
        |r| r.get(0),
    )?;

    let paid_or_allocated: i64 = conn.query_row(
        "SELECT COUNT(*) FROM monthly_membership_bills b \
         WHERE b.membership_id = ?1 AND (b.paid_amount > 0 OR b.discount_amount > 0)",
        rusqlite::params![membership_id],
        |r| r.get(0),
    )?;
    if paid_or_allocated > 0 {
        return Err(AppError::ValidationError(
            "Cannot adjust membership start date: payments or discounts already recorded".into(),
        ));
    }

    conn.execute(
        "DELETE FROM monthly_membership_bills WHERE membership_id = ?1",
        rusqlite::params![membership_id],
    )?;

    let now = now_iso8601();
    conn.execute(
        "UPDATE memberships SET enrollment_date = ?2, billing_start_date = ?2, updated_at = ?3 \
         WHERE id = ?1",
        rusqlite::params![membership_id, normalized_start, now],
    )?;

    ensure_monthly_billing_generated(conn, &member_id)?;
    Ok(())
}

/// Creates a conservative ledger membership for pre-ledger data. Already-paid
/// legacy coverage is honored; recurring billing starts when that coverage expires.
fn ensure_legacy_membership(
    conn: &Connection,
    member_id: &str,
) -> Result<Option<Membership>, AppError> {
    if let Some(mut m) = billing_repository::get_open_membership(conn, member_id)? {
        if let Some(member) = member_repository::get_operational_by_id(conn, member_id)? {
            if let Some(ref adm) = member.admission_date {
                if let (Ok(adm_date), Ok(bstart_date), Ok(today_date)) = (
                    parse_date(adm),
                    parse_date(&m.billing_start_date),
                    parse_date(&today_iso()),
                ) {
                    if adm_date < bstart_date && adm_date <= today_date {
                        let other_memberships: i64 = conn.query_row(
                            "SELECT COUNT(*) FROM memberships WHERE member_id = ?1 AND id != ?2",
                            rusqlite::params![member_id, m.id],
                            |r| r.get(0),
                        )?;
                        let has_payments = member_repository::has_any_payments(conn, member_id)?;
                        if other_memberships == 0 && !has_payments {
                            let paid_or_allocated: i64 = conn.query_row(
                                "SELECT COUNT(*) FROM monthly_membership_bills b \
                                 WHERE b.membership_id = ?1 AND (b.paid_amount > 0 OR b.discount_amount > 0)",
                                rusqlite::params![m.id],
                                |r| r.get(0),
                            )?;
                            if paid_or_allocated == 0 {
                                let normalized_adm = adm_date.format("%Y-%m-%d").to_string();
                                conn.execute(
                                    "DELETE FROM monthly_membership_bills WHERE membership_id = ?1",
                                    rusqlite::params![m.id],
                                )?;
                                let now = now_iso8601();
                                conn.execute(
                                    "UPDATE memberships SET enrollment_date = ?2, billing_start_date = ?2, updated_at = ?3 \
                                     WHERE id = ?1",
                                    rusqlite::params![m.id, normalized_adm, now],
                                )?;
                                m.enrollment_date = normalized_adm.clone();
                                m.billing_start_date = normalized_adm;
                            }
                        }
                    }
                }
            }
        }
        return Ok(Some(m));
    }
    if billing_repository::has_membership_history(conn, member_id)? {
        return Ok(None);
    }
    let member = member_repository::get_operational_by_id(conn, member_id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Member '{member_id}' not found")))?;
    if member.is_archived {
        return Ok(None);
    }
    let Some(plan_id) = member.membership_plan_id else {
        return Ok(None);
    };
    let plan = membership_plan_repository::get_by_id(conn, &plan_id)?
        .ok_or_else(|| AppError::NotFoundError(format!("Plan '{plan_id}' not found")))?;
    let today = parse_date(&today_iso())?;
    let legacy_parts: (Option<String>, Option<String>) = conn.query_row(
        "SELECT MIN(membership_start_date), MAX(membership_expiry_date) FROM payments \
         WHERE member_id=?1 AND membership_plan_id=?2 AND is_voided=0",
        rusqlite::params![member_id, plan_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let legacy: Option<(String, String)> = legacy_parts.0.zip(legacy_parts.1);
    let today_str = today_iso();
    let admission_iso = member
        .admission_date
        .as_deref()
        .filter(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok())
        .filter(|d| *d <= today_str.as_str())
        .unwrap_or(today_str.as_str());
    let admission_date = parse_date(admission_iso).unwrap_or(today);

    let enrollment = legacy
        .as_ref()
        .map(|v| v.0.clone())
        .unwrap_or_else(|| admission_iso.to_string());
    let billing_start = legacy
        .and_then(|v| parse_date(&v.1).ok())
        .unwrap_or(admission_date);
    let now = now_iso8601();
    let membership = Membership {
        id: uuid::Uuid::new_v4().to_string(),
        member_id: member_id.into(),
        membership_plan_id: plan_id,
        enrollment_date: enrollment,
        billing_start_date: billing_start.format("%Y-%m-%d").to_string(),
        agreed_fee: plan.price,
        billing_cycle_days: plan.duration_days,
        status: "active".into(),
        status_changed_at: today_iso(),
        ended_at: None,
        created_at: now.clone(),
        updated_at: now,
    };
    billing_repository::create_membership(conn, &membership)?;
    Ok(Some(membership))
}

/// Day-prorated fee for an inclusive coverage window. Rounded to the nearest
/// rupee with a minimum of 1 (free plans stay at 0).
pub fn prorated_amount(agreed_fee: i64, cycle_days: i64, days: i64) -> i64 {
    if agreed_fee <= 0 || days <= 0 || cycle_days <= 0 {
        return 0;
    }
    let numerator = i128::from(agreed_fee) * i128::from(days);
    let cycle = i128::from(cycle_days);
    let rounded = (numerator + cycle / 2) / cycle;
    i64::try_from(rounded.max(1)).unwrap_or(i64::MAX)
}

pub fn ensure_monthly_billing_generated(
    conn: &Connection,
    member_id: &str,
) -> Result<usize, AppError> {
    ensure_billing_generated_at(conn, member_id, parse_date(&today_iso())?)
}

pub(crate) fn ensure_billing_generated_at(
    conn: &Connection,
    member_id: &str,
    current: NaiveDate,
) -> Result<usize, AppError> {
    let Some(membership) = ensure_legacy_membership(conn, member_id)? else {
        return Ok(0);
    };
    if membership.status != "active" || membership.ended_at.is_some() {
        return Ok(0);
    }
    ensure_membership_billing_generated_at(conn, &membership, current, current, false)
}

/// Restores missing cycle bills for a specific membership — including closed
/// memberships — through its applicable end date (`min(ended_at, today)` when
/// closed, or `today` when still open).
pub(crate) fn restore_membership_billing(
    conn: &Connection,
    membership_id: &str,
) -> Result<usize, AppError> {
    let Some(membership) = billing_repository::get_membership_by_id(conn, membership_id)? else {
        return Ok(0);
    };
    let today = parse_date(&today_iso())?;
    let generate_through = match membership.ended_at.as_deref() {
        Some(ended) => parse_date(ended)?.min(today),
        None => today,
    };
    ensure_membership_billing_generated_at(conn, &membership, generate_through, today, true)
}

fn ensure_membership_billing_generated_at(
    conn: &Connection,
    membership: &Membership,
    generate_through: NaiveDate,
    status_as_of: NaiveDate,
    scope_due_update: bool,
) -> Result<usize, AppError> {
    let cycle_days = i64::from(membership.billing_cycle_days);
    let enrollment = parse_date(&membership.enrollment_date)?;
    let configured_start = parse_date(&membership.billing_start_date)?;
    let now = now_iso8601();
    if configured_start < enrollment {
        let first_end = enrollment + Duration::days(cycle_days - 1);
        billing_repository::normalize_initial_cycle(
            conn,
            &membership.id,
            &membership.enrollment_date,
            &first_end.format("%Y-%m-%d").to_string(),
            &now,
        )?;
    }
    let mut cursor = configured_start.max(enrollment);
    let mut inserted = 0;
    let postpaid = is_postpaid(conn);
    while cursor <= generate_through {
        let following = cursor + Duration::days(cycle_days);
        let period_end = following - Duration::days(1);
        let cursor_str = cursor.format("%Y-%m-%d").to_string();
        let period_end_str = period_end.format("%Y-%m-%d").to_string();
        // A custom (or already recorded) coverage window may occupy part of this
        // proposed cycle. Bill any uncovered prefix first, then jump past it.
        if let Some((overlap_start, overlap_end)) = billing_repository::first_overlapping_bill(
            conn,
            &membership.id,
            &cursor_str,
            &period_end_str,
        )? {
            let overlap_start = parse_date(&overlap_start)?;
            let overlap_end = parse_date(&overlap_end)?;
            if cursor < overlap_start {
                let gap_end = overlap_start - Duration::days(1);
                let gap_days = (gap_end - cursor).num_days() + 1;
                let gap_start_str = cursor.format("%Y-%m-%d").to_string();
                let gap_end_str = gap_end.format("%Y-%m-%d").to_string();
                let bill = MonthlyBill {
                    id: uuid::Uuid::new_v4().to_string(),
                    membership_id: membership.id.clone(),
                    member_id: membership.member_id.clone(),
                    membership_plan_id: membership.membership_plan_id.clone(),
                    billing_period: cycle_key(cursor),
                    period_start: gap_start_str.clone(),
                    period_end: gap_end_str.clone(),
                    due_date: if postpaid {
                        gap_end_str
                    } else {
                        gap_start_str
                    },
                    expected_amount: prorated_amount(
                        membership.agreed_fee,
                        cycle_days,
                        gap_days,
                    ),
                    paid_amount: 0,
                    discount_amount: 0,
                    status: if status_as_of < overlap_start {
                        "CURRENT".into()
                    } else {
                        "DUE".into()
                    },
                    coverage_kind: "cycle".into(),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                };
                if billing_repository::insert_bill(conn, &bill)? {
                    inserted += 1;
                }
            }
            let next = overlap_end + Duration::days(1);
            if next <= cursor {
                break;
            }
            cursor = next;
            continue;
        }
        let bill = MonthlyBill {
            id: uuid::Uuid::new_v4().to_string(),
            membership_id: membership.id.clone(),
            member_id: membership.member_id.clone(),
            membership_plan_id: membership.membership_plan_id.clone(),
            billing_period: cycle_key(cursor),
            period_start: cursor_str.clone(),
            period_end: period_end_str.clone(),
            due_date: if postpaid {
                period_end_str
            } else {
                cursor_str
            },
            expected_amount: membership.agreed_fee,
            paid_amount: 0,
            discount_amount: 0,
            status: if (postpaid && status_as_of < period_end)
                || (!postpaid && status_as_of < following)
            {
                "CURRENT".into()
            } else {
                "DUE".into()
            },
            coverage_kind: "cycle".into(),
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        if billing_repository::insert_bill(conn, &bill)? {
            inserted += 1;
        }
        cursor = following;
    }
    // A CURRENT row naturally becomes DUE when its plan-duration cycle expires.
    let status_as_of_str = status_as_of.format("%Y-%m-%d").to_string();
    if scope_due_update {
        if postpaid {
            conn.execute(
                "UPDATE monthly_membership_bills SET status='DUE', updated_at=?1 \
                 WHERE membership_id=?3 AND period_end <= ?2 AND paid_amount=0 AND status='CURRENT'",
                rusqlite::params![now, status_as_of_str, membership.id],
            )?;
        } else {
            conn.execute(
                "UPDATE monthly_membership_bills SET status='DUE', updated_at=?1 \
                 WHERE membership_id=?3 AND period_end < ?2 AND paid_amount=0 AND status='CURRENT'",
                rusqlite::params![now, status_as_of_str, membership.id],
            )?;
        }
    } else if postpaid {
        conn.execute(
            "UPDATE monthly_membership_bills SET status='DUE', updated_at=?1 \
             WHERE period_end <= ?2 AND paid_amount=0 AND status='CURRENT'",
            rusqlite::params![now, status_as_of_str],
        )?;
    } else {
        conn.execute(
            "UPDATE monthly_membership_bills SET status='DUE', updated_at=?1 \
             WHERE period_end < ?2 AND paid_amount=0 AND status='CURRENT'",
            rusqlite::params![now, status_as_of_str],
        )?;
    }
    Ok(inserted)
}

/// Total unresolved amount across a member's outstanding bills. Under postpaid
/// billing only periods that have already ended are considered due; the running
/// period is not owed until its end date.
pub fn outstanding_amount(conn: &Connection, member_id: &str) -> Result<i64, AppError> {
    let postpaid = is_postpaid(conn);
    let today = today_iso();
    let bills = billing_repository::list_outstanding_bills(conn, member_id)?;
    Ok(bills
        .iter()
        .filter(|b| !postpaid || b.period_end.as_str() <= today.as_str())
        .map(|b| (b.expected_amount - b.paid_amount - b.discount_amount).max(0))
        .sum())
}

/// Whether fees are collected at period end (`postpaid`, default) or period
/// start (`prepaid`).
pub fn is_postpaid(conn: &Connection) -> bool {
    crate::repositories::settings_repository::get_billing_settings(conn).timing == "postpaid"
}

/// Money already collected for billing periods that have not started yet
/// (period start strictly after today). Future bill rows only exist when a
/// member prepays via the advance payment flow, so this equals the unused
/// credit the member holds on account.
pub fn advance_credit(conn: &Connection, member_id: &str) -> Result<i64, AppError> {
    let today = today_iso();
    let bills = billing_repository::list_member_bills(conn, member_id)?;
    Ok(bills
        .iter()
        .filter(|b| b.period_start.as_str() > today.as_str())
        .map(|b| b.paid_amount)
        .sum())
}

/// The last calendar day the member is fully paid through: the maximum
/// `period_end` across bill rows that are fully settled.
pub fn paid_through(conn: &Connection, member_id: &str) -> Result<Option<String>, AppError> {
    let bills = billing_repository::list_member_bills(conn, member_id)?;
    Ok(bills
        .iter()
        .filter(|b| b.paid_amount + b.discount_amount >= b.expected_amount)
        .map(|b| b.period_end.as_str())
        .max()
        .map(str::to_string))
}

/// The first day of the next unpaid period for a member's active membership:
/// one day after the latest recorded bill period, or the membership's billing
/// start when no bills exist yet. Advancing from here structurally prevents
/// overlapping coverage.
pub fn next_billing_start(conn: &Connection, member_id: &str) -> Result<String, AppError> {
    let Some(membership) = billing_repository::get_open_membership(conn, member_id)? else {
        return Err(AppError::ValidationError(
            "Member has no active membership to extend".into(),
        ));
    };
    let bills = billing_repository::list_member_bills(conn, member_id)?;
    let last_end = bills
        .iter()
        .filter(|b| b.membership_id == membership.id)
        .map(|b| b.period_end.as_str())
        .max();
    match last_end {
        Some(end) => {
            let date = parse_date(end)? + Duration::days(1);
            Ok(date.format("%Y-%m-%d").to_string())
        }
        None => Ok(membership.billing_start_date),
    }
}

/// Computes the coverage windows for `count` consecutive plan cycles starting
/// at `from_date`, using the member's enrolled plan cycle length. Shared by the
/// advance preview and creation paths so coverage can never diverge.
pub fn advance_periods(
    membership: &Membership,
    from_date: NaiveDate,
    count: u32,
) -> Vec<AdvancePeriod> {
    let cycle_days = i64::from(membership.billing_cycle_days);
    let mut periods = Vec::with_capacity(count as usize);
    let mut cursor = from_date;
    for _ in 0..count {
        let following = cursor + Duration::days(cycle_days);
        let period_end = following - Duration::days(1);
        periods.push(AdvancePeriod {
            billing_period: cycle_key(cursor),
            period_start: cursor.format("%Y-%m-%d").to_string(),
            period_end: period_end.format("%Y-%m-%d").to_string(),
        });
        cursor = following;
    }
    periods
}

/// Persists future bill rows (one per advance period) for the member's active
/// membership so a normal FIFO allocation can target them. Refuses to create a
/// period that is already recorded, guaranteeing no overlapping coverage.
pub fn generate_future_bills(
    conn: &Connection,
    member_id: &str,
    from_date: &str,
    count: u32,
) -> Result<Vec<MonthlyBill>, AppError> {
    let Some(membership) = billing_repository::get_open_membership(conn, member_id)? else {
        return Err(AppError::ValidationError(
            "Member has no active membership to extend".into(),
        ));
    };
    let from = parse_date(from_date)?;
    let periods = advance_periods(&membership, from, count);
    let now = now_iso8601();
    let mut bills = Vec::with_capacity(periods.len());
    for period in periods {
        if billing_repository::bill_exists_for_start(conn, &membership.id, &period.period_start)? {
            return Err(AppError::ConflictError(format!(
                "Period '{}' is already recorded for this membership",
                period.billing_period
            )));
        }
        let bill = MonthlyBill {
            id: uuid::Uuid::new_v4().to_string(),
            membership_id: membership.id.clone(),
            member_id: membership.member_id.clone(),
            membership_plan_id: membership.membership_plan_id.clone(),
            billing_period: period.billing_period.clone(),
            period_start: period.period_start.clone(),
            period_end: period.period_end.clone(),
            due_date: period.period_start.clone(),
            expected_amount: membership.agreed_fee,
            paid_amount: 0,
            discount_amount: 0,
            status: "CURRENT".into(),
            coverage_kind: "cycle".into(),
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        if billing_repository::insert_bill(conn, &bill)? {
            bills.push(bill);
        }
    }
    Ok(bills)
}

/// Computes the status a bill should carry given its cash paid and discount
/// balances. A bill is PAID once cash + discount covers its expected amount.
pub fn bill_status(
    _period_start: &str,
    period_end: &str,
    paid: i64,
    discount: i64,
    expected: i64,
    today: &str,
) -> &'static str {
    if expected - paid - discount <= 0 {
        return "PAID";
    }
    if paid > 0 || discount > 0 {
        return "PARTIALLY_PAID";
    }
    if period_end >= today {
        return "CURRENT";
    }
    "DUE"
}

/// Allocates `amount` across the given bills oldest-first, recording one ledger
/// allocation per bill and updating each bill's paid balance/status. Returns an
/// error if the amount cannot be fully allocated. Shared by normal and advance
/// payment creation.
pub fn allocate_payment(
    conn: &Connection,
    payment_id: &str,
    targets: &[MonthlyBill],
    amount: i64,
    now: &str,
) -> Result<(), AppError> {
    let mut remaining = amount;
    for bill in targets {
        if remaining <= 0 {
            break;
        }
        let due = (bill.expected_amount - bill.paid_amount - bill.discount_amount).max(0);
        if due <= 0 {
            continue;
        }
        let allocated = remaining.min(due);
        billing_repository::create_bill_allocation(
            conn,
            payment_id,
            &bill.id,
            &bill.membership_plan_id,
            &bill.period_start,
            &bill.period_end,
            allocated,
            now,
        )?;
        let paid = bill.paid_amount + allocated;
        let status = if paid + bill.discount_amount >= bill.expected_amount {
            "PAID"
        } else {
            "PARTIALLY_PAID"
        };
        billing_repository::set_bill_paid(conn, &bill.id, paid, status, now)?;
        remaining -= allocated;
    }
    if remaining != 0 {
        return Err(AppError::ValidationError(
            "Payment could not be fully allocated".into(),
        ));
    }
    Ok(())
}

pub fn get_billing_summary(
    conn: &Connection,
    member_id: &str,
) -> Result<MembershipBillingSummary, AppError> {
    ensure_monthly_billing_generated(conn, member_id)?;
    let membership = match billing_repository::get_open_membership(conn, member_id)? {
        some @ Some(_) => some,
        None => billing_repository::get_latest_membership(conn, member_id)?,
    };
    let today = today_iso();
    let postpaid = is_postpaid(conn);
    let bills = billing_repository::list_member_bills(conn, member_id)?;
    let unpaid = |b: &MonthlyBill| (b.expected_amount - b.paid_amount - b.discount_amount).max(0);
    let previous_dues: i64 = if postpaid {
        bills
            .iter()
            .filter(|b| b.period_end.as_str() <= today.as_str())
            .map(unpaid)
            .sum()
    } else {
        bills
            .iter()
            .filter(|b| b.period_end.as_str() < today.as_str())
            .map(unpaid)
            .sum()
    };
    let current_month_fee: i64 = if postpaid {
        bills
            .iter()
            .filter(|b| {
                b.period_start.as_str() <= today.as_str() && b.period_end.as_str() > today.as_str()
            })
            .map(unpaid)
            .sum()
    } else {
        bills
            .iter()
            .filter(|b| {
                b.period_start.as_str() <= today.as_str() && b.period_end.as_str() >= today.as_str()
            })
            .map(unpaid)
            .sum()
    };
    let total_outstanding: i64 = if postpaid {
        previous_dues
    } else {
        bills.iter().map(unpaid).sum()
    };
    let plan_name = match &membership {
        Some(m) => {
            membership_plan_repository::get_by_id(conn, &m.membership_plan_id)?.map(|p| p.name)
        }
        None => None,
    };
    let paid_through = paid_through(conn, member_id)?;
    let (last_payment_date, legacy_expiry): (Option<String>, Option<String>) = conn.query_row(
        "SELECT MAX(payment_date), MAX(membership_expiry_date) FROM payments \
         WHERE member_id=?1 AND is_voided=0",
        rusqlite::params![member_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let coverage_end = bills
        .iter()
        .filter(|b| {
            unpaid(b) == 0
                || (postpaid && b.period_start.as_str() <= today.as_str())
        })
        .map(|b| b.period_end.as_str())
        .max()
        .map(str::to_string)
        .or_else(|| legacy_expiry.clone());
    let today_date = parse_date(&today)?;
    let days_since_last_payment = last_payment_date
        .as_deref()
        .and_then(|value| parse_date(value).ok())
        .map(|date| (today_date - date).num_days());
    let initial_cycle_end = if paid_through.is_none() && legacy_expiry.is_none() {
        bills
            .iter()
            .filter(|b| {
                membership
                    .as_ref()
                    .map_or(true, |m| b.membership_id == m.id)
            })
            .map(|b| b.period_end.as_str())
            .min()
    } else {
        None
    };
    let days_left = paid_through
        .as_deref()
        .or(legacy_expiry.as_deref())
        .or(initial_cycle_end)
        .and_then(|value| parse_date(value).ok())
        .map(|date| (date - today_date).num_days());
    Ok(MembershipBillingSummary {
        membership_id: membership.as_ref().map(|m| m.id.clone()),
        membership_plan_id: membership.as_ref().map(|m| m.membership_plan_id.clone()),
        plan_name,
        monthly_fee: membership.as_ref().map(|m| m.agreed_fee).unwrap_or(0),
        billing_cycle_days: membership.as_ref().map(|m| m.billing_cycle_days),
        enrollment_date: membership.as_ref().map(|m| m.enrollment_date.clone()),
        membership_status: membership.as_ref().map(|m| m.status.clone()),
        previous_dues,
        current_month_fee,
        total_outstanding,
        paid_through,
        coverage_end,
        last_payment_date,
        days_since_last_payment,
        days_left,
        bills: bills.into_iter().map(MonthlyBillResponse::from).collect(),
    })
}

pub fn end_active_membership(
    conn: &Connection,
    member_id: &str,
    status: &str,
    date: &str,
) -> Result<(), AppError> {
    if let Some(m) = billing_repository::get_open_membership(conn, member_id)? {
        billing_repository::end_membership(conn, &m.id, status, date, &now_iso8601())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::migrations;
    use crate::dto::payment::CreatePaymentRequest;
    use rusqlite::{params, Connection};

    fn setup() -> (Connection, String, String) {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        migrations::run_migrations(&mut conn).unwrap();
        crate::repositories::settings_repository::save_billing_settings(
            &conn,
            &crate::repositories::settings_repository::BillingSettings {
                timing: "prepaid".into(),
            },
        )
        .unwrap();
        let now = now_iso8601();
        let member = "member-1".to_string();
        let plan = "plan-1".to_string();
        conn.execute("INSERT INTO membership_plans(id,name,duration_days,price,is_active,created_at,updated_at) VALUES(?1,'Monthly',30,2000,1,?2,?2)", params![plan,now]).unwrap();
        conn.execute("INSERT INTO members(id,member_number,full_name,membership_plan_id,is_archived,created_at,updated_at) VALUES(?1,'GYM-1','Ali',?2,0,?3,?3)", params![member,plan,now]).unwrap();
        (conn, member, plan)
    }

    #[test]
    fn generation_is_idempotent_and_crosses_years() {
        let (conn, member, plan) = setup();
        let current = parse_date(&today_iso()).unwrap();
        let start = current - Duration::days(300);
        create_membership_for_plan(&conn, &member, &plan, &start.format("%Y-%m-%d").to_string(), None)
            .unwrap();
        ensure_monthly_billing_generated(&conn, &member).unwrap();
        ensure_monthly_billing_generated(&conn, &member).unwrap();
        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        assert_eq!(bills.len(), 11);
        let unique: std::collections::HashSet<_> =
            bills.iter().map(|b| &b.billing_period).collect();
        assert_eq!(unique.len(), bills.len());
    }

    #[test]
    fn partial_payment_allocates_oldest_first_and_void_reverses_it() {
        let (conn, member, plan) = setup();
        let current = parse_date(&today_iso()).unwrap();
        let start = current - Duration::days(90);
        create_membership_for_plan(&conn, &member, &plan, &start.format("%Y-%m-%d").to_string(), None)
            .unwrap();
        let payment = crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: member.clone(),
                membership_plan_id: plan,
                amount: 5000,
                payment_method: "Cash".into(),
                payment_date: today_iso(),
                payment_month: None, description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("fifo-test".into()),
                discounts: None,
                bill_ids: None,
            },
        )
        .unwrap();
        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        assert_eq!(
            (
                bills[0].paid_amount,
                bills[1].paid_amount,
                bills[2].paid_amount,
                bills[3].paid_amount
            ),
            (2000, 2000, 1000, 0)
        );
        assert_eq!(
            get_billing_summary(&conn, &member)
                .unwrap()
                .total_outstanding,
            3000
        );
        crate::services::payment_service::void_payment(&conn, &payment.id, "test reversal")
            .unwrap();
        assert_eq!(
            get_billing_summary(&conn, &member)
                .unwrap()
                .total_outstanding,
            8000
        );
    }

    #[test]
    fn advance_credit_sums_only_future_bills_paid_in_advance() {
        let (conn, member, plan) = setup();
        create_membership_for_plan(&conn, &member, &plan, &today_iso(), None).unwrap();
        ensure_monthly_billing_generated(&conn, &member).unwrap();
        let from = next_billing_start(&conn, &member).unwrap();
        generate_future_bills(&conn, &member, &from, 3).unwrap();
        assert_eq!(advance_credit(&conn, &member).unwrap(), 0);
        crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: member.clone(),
                membership_plan_id: plan,
                amount: 8000,
                payment_method: "Cash".into(),
                payment_date: today_iso(),
                payment_month: None, description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("adv-credit".into()),
                discounts: None,
                bill_ids: None,
            },
        )
        .unwrap();
        // 2000 settles the current bill; 6000 covers three future periods.
        assert_eq!(outstanding_amount(&conn, &member).unwrap(), 0);
        assert_eq!(advance_credit(&conn, &member).unwrap(), 6000);
    }

    #[test]
    fn ended_membership_does_not_generate_future_bills() {
        let (conn, member, plan) = setup();
        create_membership_for_plan(&conn, &member, &plan, &today_iso(), None).unwrap();
        end_active_membership(&conn, &member, "cancelled", &today_iso()).unwrap();
        assert_eq!(ensure_monthly_billing_generated(&conn, &member).unwrap(), 0);
        assert_eq!(
            billing_repository::list_member_bills(&conn, &member)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn duplicate_request_returns_original_payment() {
        let (conn, member, plan) = setup();
        create_membership_for_plan(&conn, &member, &plan, &today_iso(), None).unwrap();
        let make_request = || CreatePaymentRequest {
            member_id: member.clone(),
            membership_plan_id: plan.clone(),
            amount: 1000,
            payment_method: "Cash".into(),
            payment_date: today_iso(),
            payment_month: None, description: None,
            reference: None,
            notes: None,
            idempotency_key: Some("same-request".into()),
            discounts: None,
            bill_ids: None,
        };
        let first =
            crate::services::payment_service::create_payment(&conn, make_request()).unwrap();
        let retry =
            crate::services::payment_service::create_payment(&conn, make_request()).unwrap();
        assert_eq!(first.id, retry.id);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM payments", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn receipt_failure_rolls_back_payment_and_allocations() {
        let (conn, member, plan) = setup();
        create_membership_for_plan(&conn, &member, &plan, &today_iso(), None).unwrap();
        conn.execute_batch("CREATE TRIGGER fail_receipt BEFORE INSERT ON receipts BEGIN SELECT RAISE(ABORT, 'receipt failed'); END;").unwrap();
        let result = crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: member.clone(),
                membership_plan_id: plan,
                amount: 1000,
                payment_method: "Cash".into(),
                payment_date: today_iso(),
                payment_month: None, description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("rollback-test".into()),
                discounts: None,
                bill_ids: None,
            },
        );
        assert!(result.is_err());
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM payments", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        assert_eq!(
            billing_repository::list_member_bills(&conn, &member).unwrap()[0].paid_amount,
            0
        );
    }

    #[test]
    fn one_day_test_plan_stays_in_recurring_dues_workflow() {
        let (conn, member, _) = setup();
        let now = now_iso8601();
        conn.execute(
            "INSERT INTO membership_plans(id,name,duration_days,price,is_active,created_at,updated_at) \
             VALUES('day-pass','1 day',1,100,1,?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "UPDATE members SET membership_plan_id='day-pass' WHERE id=?1",
            params![member],
        )
        .unwrap();

        let payment = crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: member.clone(),
                membership_plan_id: "day-pass".into(),
                amount: 100,
                payment_method: "Cash".into(),
                payment_date: today_iso(),
                payment_month: None, description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("day-pass-payment".into()),
                discounts: None,
                bill_ids: None,
            },
        )
        .unwrap();

        assert_eq!(payment.amount, 100);
        assert!(billing_repository::get_open_membership(&conn, &member)
            .unwrap()
            .is_some());
        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        assert_eq!(bills.len(), 1);
        assert_eq!(bills[0].status, "PAID");
        assert_eq!(ensure_monthly_billing_generated(&conn, &member).unwrap(), 0);

        let today = parse_date(&today_iso()).unwrap();
        assert_eq!(
            ensure_billing_generated_at(&conn, &member, today + Duration::days(1)).unwrap(),
            1
        );
        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        assert_eq!(bills.len(), 2);
        assert_eq!(
            bills[1].period_start,
            (today + Duration::days(1)).format("%Y-%m-%d").to_string()
        );
        assert_eq!(bills[1].expected_amount, 100);
        assert_eq!(bills[1].status, "CURRENT");

        // Reopening after two more missed daily cycles catches up once, without duplicates.
        assert_eq!(
            ensure_billing_generated_at(&conn, &member, today + Duration::days(3)).unwrap(),
            2
        );
        assert_eq!(
            ensure_billing_generated_at(&conn, &member, today + Duration::days(3)).unwrap(),
            0
        );
        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        assert_eq!(bills.len(), 4);
        assert_eq!(bills[1].status, "DUE");
        assert_eq!(bills[2].status, "DUE");
        assert_eq!(bills[3].status, "CURRENT");
    }

    #[test]
    fn seven_day_plan_renews_when_each_week_expires() {
        let (conn, member, _) = setup();
        let now = now_iso8601();
        conn.execute(
            "INSERT INTO membership_plans(id,name,duration_days,price,is_active,created_at,updated_at) \
             VALUES('weekly','Weekly',7,700,1,?1,?1)",
            params![now],
        )
        .unwrap();
        let today = parse_date(&today_iso()).unwrap();
        let start = today - Duration::days(14);
        create_membership_for_plan(
            &conn,
            &member,
            "weekly",
            &start.format("%Y-%m-%d").to_string(),
            None,
        )
        .unwrap();

        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        assert_eq!(bills.len(), 3);
        assert_eq!(bills[0].period_start, start.format("%Y-%m-%d").to_string());
        assert_eq!(
            bills[0].period_end,
            (start + Duration::days(6)).format("%Y-%m-%d").to_string()
        );
        assert_eq!(bills[2].period_start, today.format("%Y-%m-%d").to_string());
        assert_eq!(bills[2].status, "CURRENT");
    }

    #[test]
    fn postpaid_excludes_running_period_from_outstanding_and_dates_due_at_end() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        migrations::run_migrations(&mut conn).unwrap();
        // Fresh database: billing timing defaults to postpaid.
        let now = now_iso8601();
        conn.execute(
            "INSERT INTO membership_plans(id,name,duration_days,price,is_active,created_at,updated_at) \
             VALUES('plan-1','Monthly',30,2000,1,?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO members(id,member_number,full_name,membership_plan_id,is_archived,created_at,updated_at) \
             VALUES('member-1','GYM-1','Ali','plan-1',0,?1,?1)",
            params![now],
        )
        .unwrap();
        let current = parse_date(&today_iso()).unwrap();
        let start = current - Duration::days(40);
        create_membership_for_plan(
            &conn,
            "member-1",
            "plan-1",
            &start.format("%Y-%m-%d").to_string(),
            None,
        )
        .unwrap();

        let summary = get_billing_summary(&conn, "member-1").unwrap();
        assert_eq!(summary.bills.len(), 2);
        assert_eq!(summary.bills[0].status, "DUE");
        assert_eq!(summary.bills[0].due_date, summary.bills[0].period_end);
        assert_eq!(summary.previous_dues, 2000);
        assert_eq!(summary.current_month_fee, 2000);
        assert_eq!(summary.total_outstanding, 2000);
    }

    #[test]
    fn switching_to_postpaid_does_not_make_running_period_outstanding() {
        let (conn, member, plan) = setup();
        let current = parse_date(&today_iso()).unwrap();
        let start = current - Duration::days(40);
        create_membership_for_plan(
            &conn,
            &member,
            &plan,
            &start.format("%Y-%m-%d").to_string(),
            None,
        )
        .unwrap();

        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        assert_eq!(bills.len(), 2);
        // Prepaid-created rows keep their stored due date.
        assert_eq!(bills[0].due_date, bills[0].period_start);
        assert_eq!(bills[1].due_date, bills[1].period_start);
        assert!(bills[1].period_end.as_str() > today_iso().as_str());

        crate::repositories::settings_repository::save_billing_settings(
            &conn,
            &crate::repositories::settings_repository::BillingSettings {
                timing: "postpaid".into(),
            },
        )
        .unwrap();

        let summary = get_billing_summary(&conn, &member).unwrap();
        assert_eq!(summary.previous_dues, 2000);
        assert_eq!(summary.current_month_fee, 2000);
        assert_eq!(summary.total_outstanding, 2000);
        assert_eq!(outstanding_amount(&conn, &member).unwrap(), 2000);
        assert_eq!(
            billing_repository::total_outstanding(&conn).unwrap(),
            2000
        );
    }

    #[test]
    fn prepaid_unpaid_successor_does_not_extend_coverage() {
        let (conn, member, plan) = setup();
        let current = parse_date(&today_iso()).unwrap();
        let start = current - Duration::days(40);
        create_membership_for_plan(
            &conn,
            &member,
            &plan,
            &start.format("%Y-%m-%d").to_string(),
            None,
        )
        .unwrap();

        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        let first = bills.first().unwrap();
        crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: member.clone(),
                membership_plan_id: plan,
                amount: first.expected_amount,
                payment_method: "Cash".into(),
                payment_date: today_iso(),
                payment_month: None,
                description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("coverage-first".into()),
                discounts: None,
                bill_ids: Some(vec![first.id.clone()]),
            },
        )
        .unwrap();

        let summary = get_billing_summary(&conn, &member).unwrap();
        assert_eq!(summary.paid_through.as_deref(), Some(first.period_end.as_str()));
        assert_eq!(summary.coverage_end.as_deref(), Some(first.period_end.as_str()));
    }

    #[test]
    fn generation_bills_gap_before_a_later_custom_window() {
        let (conn, member, plan) = setup();
        let current = parse_date(&today_iso()).unwrap();
        let start = current - Duration::days(40);
        create_membership_for_plan(
            &conn,
            &member,
            &plan,
            &start.format("%Y-%m-%d").to_string(),
            None,
        )
        .unwrap();

        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        let last_end = parse_date(&bills.last().unwrap().period_end).unwrap();
        let custom_from = last_end + Duration::days(2);
        let custom_to = custom_from + Duration::days(4);
        crate::services::custom_payment_service::create(
            &conn,
            crate::dto::custom_payment::CreateCustomPaymentRequest {
                member_id: member.clone(),
                membership_plan_id: plan,
                from_date: custom_from.format("%Y-%m-%d").to_string(),
                to_date: custom_to.format("%Y-%m-%d").to_string(),
                payment_method: "Cash".into(),
                payment_date: None,
                payment_month: None,
                notes: None,
                expected_amount: None,
                idempotency_key: Some("gap-custom".into()),
            },
        )
        .unwrap();

        ensure_billing_generated_at(&conn, &member, custom_to + Duration::days(40)).unwrap();
        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        let gap_start = (last_end + Duration::days(1)).format("%Y-%m-%d").to_string();
        let gap_end = (custom_from - Duration::days(1)).format("%Y-%m-%d").to_string();
        let gap = bills
            .iter()
            .find(|b| b.period_start == gap_start && b.period_end == gap_end)
            .expect("uncovered prefix should be billed");
        assert_eq!(gap.expected_amount, prorated_amount(2000, 30, 1));
        for pair in bills.windows(2) {
            assert!(pair[0].period_end < pair[1].period_start);
        }
    }

    #[test]
    fn days_left_and_days_since_last_payment_adjust_with_payments_under_postpaid() {
        let (conn, member, plan) = setup();
        crate::repositories::settings_repository::save_billing_settings(
            &conn,
            &crate::repositories::settings_repository::BillingSettings {
                timing: "postpaid".into(),
            },
        )
        .unwrap();

        let today = parse_date(&today_iso()).unwrap();
        let start = today - Duration::days(45);
        create_membership_for_plan(
            &conn,
            &member,
            &plan,
            &start.format("%Y-%m-%d").to_string(),
            None,
        )
        .unwrap();

        let bills = billing_repository::list_member_bills(&conn, &member).unwrap();
        assert_eq!(bills.len(), 2, "expected one past bill and one running current bill");
        let first = &bills[0];
        let second = &bills[1];

        // Before any payment, days_left counts from the member's first cycle (anchored
        // to admission/enrollment) — not the running unpaid second cycle — while
        // days_since_last_payment remains None.
        let before_any = get_billing_summary(&conn, &member).unwrap();
        let expected_first_days_left = (parse_date(&first.period_end).unwrap() - today).num_days();
        assert_eq!(before_any.days_left, Some(expected_first_days_left));
        assert_eq!(before_any.days_since_last_payment, None);

        // Pay the first period with an older payment date (20 days ago).
        let earlier_payment_date = (today - Duration::days(20)).format("%Y-%m-%d").to_string();
        crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: member.clone(),
                membership_plan_id: plan.clone(),
                amount: first.expected_amount,
                payment_method: "Cash".into(),
                payment_date: earlier_payment_date,
                payment_month: None,
                description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("days-left-first".into()),
                discounts: None,
                bill_ids: Some(vec![first.id.clone()]),
            },
        )
        .unwrap();

        let after_first = get_billing_summary(&conn, &member).unwrap();
        assert_eq!(after_first.days_left, Some(expected_first_days_left));
        assert_eq!(after_first.days_since_last_payment, Some(20));

        // Pay the running current period today; both days_left and days_since_last_payment adjust.
        let second_payment = crate::services::payment_service::create_payment(
            &conn,
            CreatePaymentRequest {
                member_id: member.clone(),
                membership_plan_id: plan,
                amount: second.expected_amount,
                payment_method: "Cash".into(),
                payment_date: today_iso(),
                payment_month: None,
                description: None,
                reference: None,
                notes: None,
                idempotency_key: Some("days-left-second".into()),
                discounts: None,
                bill_ids: Some(vec![second.id.clone()]),
            },
        )
        .unwrap();

        let after_second = get_billing_summary(&conn, &member).unwrap();
        let expected_second_days_left =
            (parse_date(&second.period_end).unwrap() - today).num_days();
        assert_eq!(after_second.days_left, Some(expected_second_days_left));
        assert_eq!(after_second.days_since_last_payment, Some(0));

        // Voiding the second payment reverts both metrics to the first payment.
        crate::services::payment_service::void_payment(
            &conn,
            &second_payment.id,
            "Test void",
        )
        .unwrap();

        let after_void = get_billing_summary(&conn, &member).unwrap();
        assert_eq!(after_void.days_left, Some(expected_first_days_left));
        assert_eq!(after_void.days_since_last_payment, Some(20));
    }

    #[test]
    fn new_member_days_left_starts_from_admission_date() {
        let (conn, member, plan) = setup();
        let today = parse_date(&today_iso()).unwrap();
        let admission = today - Duration::days(10);
        create_membership_for_plan(
            &conn,
            &member,
            &plan,
            &admission.format("%Y-%m-%d").to_string(),
            None,
        )
        .unwrap();

        let summary = get_billing_summary(&conn, &member).unwrap();
        // 30-day plan starting 10 days ago ends 19 days from today.
        assert_eq!(summary.days_left, Some(19));
        assert_eq!(summary.days_since_last_payment, None);
    }
}
