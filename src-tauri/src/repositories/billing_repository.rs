use rusqlite::{params, Connection, OptionalExtension};

use crate::errors::AppError;
use crate::models::{Membership, MonthlyBill};

pub fn get_open_membership(
    conn: &Connection,
    member_id: &str,
) -> Result<Option<Membership>, AppError> {
    conn.query_row(
        "SELECT id, member_id, membership_plan_id, enrollment_date, billing_start_date, agreed_fee, \
         status, status_changed_at, ended_at, created_at, updated_at, billing_cycle_days FROM memberships \
         WHERE member_id = ?1 AND ended_at IS NULL ORDER BY created_at DESC LIMIT 1",
        params![member_id], row_to_membership,
    ).optional().map_err(Into::into)
}

pub fn has_membership_history(conn: &Connection, member_id: &str) -> Result<bool, AppError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM memberships WHERE member_id=?1",
        params![member_id],
        |r| r.get(0),
    )?;
    Ok(count > 0)
}

pub fn get_membership_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<Membership>, AppError> {
    conn.query_row(
        "SELECT id, member_id, membership_plan_id, enrollment_date, billing_start_date, agreed_fee, \
         status, status_changed_at, ended_at, created_at, updated_at, billing_cycle_days FROM memberships \
         WHERE id = ?1",
        params![id],
        row_to_membership,
    )
    .optional()
    .map_err(Into::into)
}

pub fn get_latest_membership(
    conn: &Connection,
    member_id: &str,
) -> Result<Option<Membership>, AppError> {
    conn.query_row(
        "SELECT id, member_id, membership_plan_id, enrollment_date, billing_start_date, agreed_fee, \
         status, status_changed_at, ended_at, created_at, updated_at, billing_cycle_days FROM memberships \
         WHERE member_id=?1 ORDER BY created_at DESC LIMIT 1", params![member_id], row_to_membership)
        .optional().map_err(Into::into)
}

pub fn create_membership(conn: &Connection, membership: &Membership) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO memberships (id, member_id, membership_plan_id, enrollment_date, billing_start_date, \
         agreed_fee, status, status_changed_at, ended_at, created_at, updated_at, billing_cycle_days) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![membership.id, membership.member_id, membership.membership_plan_id,
            membership.enrollment_date, membership.billing_start_date, membership.agreed_fee,
            membership.status, membership.status_changed_at, membership.ended_at,
            membership.created_at, membership.updated_at, membership.billing_cycle_days],
    )?;
    Ok(())
}

pub fn end_membership(
    conn: &Connection,
    id: &str,
    status: &str,
    ended_at: &str,
    now: &str,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE memberships SET status=?2, status_changed_at=?3, ended_at=?3, updated_at=?4 WHERE id=?1 AND ended_at IS NULL",
        params![id, status, ended_at, now],
    )?;
    Ok(())
}

pub fn insert_bill(conn: &Connection, bill: &MonthlyBill) -> Result<bool, AppError> {
    let changed = conn.execute(
        "INSERT INTO monthly_membership_bills (id, membership_id, member_id, membership_plan_id, \
         billing_period, period_start, period_end, due_date, expected_amount, paid_amount, \
         discount_amount, status, coverage_kind, created_at, updated_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15) \
         ON CONFLICT(membership_id, period_start, period_end) DO NOTHING",
        params![
            bill.id,
            bill.membership_id,
            bill.member_id,
            bill.membership_plan_id,
            bill.billing_period,
            bill.period_start,
            bill.period_end,
            bill.due_date,
            bill.expected_amount,
            bill.paid_amount,
            bill.discount_amount,
            bill.status,
            bill.coverage_kind,
            bill.created_at,
            bill.updated_at
        ],
    )?;
    Ok(changed > 0)
}

pub fn bill_exists_for_start(
    conn: &Connection,
    membership_id: &str,
    period_start: &str,
) -> Result<bool, AppError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM monthly_membership_bills WHERE membership_id=?1 AND period_start=?2",
        params![membership_id, period_start],
        |r| r.get(0),
    )?;
    Ok(count > 0)
}

pub fn normalize_initial_cycle(
    conn: &Connection,
    membership_id: &str,
    enrollment_date: &str,
    period_end: &str,
    now: &str,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE memberships SET billing_start_date=?2, updated_at=?3 WHERE id=?1",
        params![membership_id, enrollment_date, now],
    )?;
    conn.execute(
        "UPDATE monthly_membership_bills SET period_start=?2, due_date=?2, period_end=?3, updated_at=?4 \
         WHERE id=(SELECT id FROM monthly_membership_bills WHERE membership_id=?1 ORDER BY period_start LIMIT 1) \
           AND period_start < ?2",
        params![membership_id, enrollment_date, period_end, now],
    )?;
    Ok(())
}

pub fn list_member_bills(conn: &Connection, member_id: &str) -> Result<Vec<MonthlyBill>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT id, membership_id, member_id, membership_plan_id, billing_period, period_start, \
         period_end, due_date, expected_amount, paid_amount, discount_amount, status, \
         coverage_kind, created_at, updated_at FROM monthly_membership_bills WHERE member_id=?1 \
         ORDER BY period_start ASC, created_at ASC")?;
    let rows = stmt
        .query_map(params![member_id], row_to_bill)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn list_unpaid_bills(
    conn: &Connection,
    member_id: &str,
) -> Result<Vec<MonthlyBill>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT id, membership_id, member_id, membership_plan_id, billing_period, period_start, \
         period_end, due_date, expected_amount, paid_amount, discount_amount, status, \
         coverage_kind, created_at, updated_at FROM monthly_membership_bills WHERE member_id=?1 AND \
         expected_amount - paid_amount - discount_amount > 0 ORDER BY period_start ASC, created_at ASC",
    )?;
    let rows = stmt
        .query_map(params![member_id], row_to_bill)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn list_outstanding_bills(
    conn: &Connection,
    member_id: &str,
) -> Result<Vec<MonthlyBill>, AppError> {
    let rows = list_unpaid_bills(conn, member_id)?;
    let postpaid = crate::repositories::settings_repository::get_billing_settings(conn).timing
        == "postpaid";
    if postpaid {
        let today = crate::utils::dates::today_iso();
        return Ok(rows
            .into_iter()
            .filter(|bill| bill.period_end.as_str() <= today.as_str())
            .collect());
    }
    Ok(rows)
}

/// True when `[start, end]` intersects any existing bill of the membership.
#[allow(dead_code)]
pub fn bill_overlaps_range(
    conn: &Connection,
    membership_id: &str,
    start: &str,
    end: &str,
) -> Result<bool, AppError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM monthly_membership_bills \
         WHERE membership_id=?1 AND NOT (period_end < ?2 OR period_start > ?3)",
        params![membership_id, start, end],
        |r| r.get(0),
    )?;
    Ok(count > 0)
}

/// Returns true if `[start, end]` overlaps any bill that already has cash paid
/// or discount applied. Untouched unpaid bills may be replaced by custom date
/// adjustments.
pub fn paid_bill_overlaps_range(
    conn: &Connection,
    membership_id: &str,
    start: &str,
    end: &str,
) -> Result<bool, AppError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM monthly_membership_bills \
         WHERE membership_id=?1 \
           AND (paid_amount > 0 OR discount_amount > 0 \
                OR EXISTS (SELECT 1 FROM payment_allocations WHERE monthly_bill_id = monthly_membership_bills.id) \
                OR EXISTS (SELECT 1 FROM payment_discounts WHERE monthly_bill_id = monthly_membership_bills.id)) \
           AND NOT (period_end < ?2 OR period_start > ?3)",
        params![membership_id, start, end],
        |r| r.get(0),
    )?;
    Ok(count > 0)
}

/// Removes untouched unpaid bills overlapping `[start, end]` as well as any
/// subsequent untouched unpaid `cycle` bills starting after `end`, so a custom
/// date adjustment cleanly replaces the unpaid period and lets billing
/// generation rebuild subsequent cycles starting at `end + 1`.
pub fn delete_overlapping_unpaid_bills(
    conn: &Connection,
    membership_id: &str,
    start: &str,
    end: &str,
) -> Result<usize, AppError> {
    let deleted = conn.execute(
        "DELETE FROM monthly_membership_bills \
         WHERE membership_id=?1 AND paid_amount = 0 AND discount_amount = 0 \
           AND ( \
               NOT (period_end < ?2 OR period_start > ?3) \
               OR (coverage_kind = 'cycle' AND period_start > ?3) \
           ) \
           AND NOT EXISTS (SELECT 1 FROM payment_allocations WHERE monthly_bill_id = monthly_membership_bills.id) \
           AND NOT EXISTS (SELECT 1 FROM payment_discounts WHERE monthly_bill_id = monthly_membership_bills.id)",
        params![membership_id, start, end],
    )?;
    Ok(deleted)
}

/// Removes untouched unpaid `cycle` bills on or after `from_start` (plus any
/// immediately preceding short gap cycle bill) so voiding a custom coverage
/// payment allows billing generation to restore the original cycle schedule.
pub fn delete_unpaid_cycle_bills_from(
    conn: &Connection,
    membership_id: &str,
    from_start: &str,
) -> Result<usize, AppError> {
    let deleted = conn.execute(
        "DELETE FROM monthly_membership_bills \
         WHERE membership_id=?1 AND coverage_kind = 'cycle' \
           AND paid_amount = 0 AND discount_amount = 0 \
           AND ( \
               period_end >= ?2 \
               OR ( \
                   period_end = date(?2, '-1 day') \
                   AND (julianday(period_end) - julianday(period_start) + 1) < ( \
                       SELECT billing_cycle_days FROM memberships WHERE id = ?1 \
                   ) \
               ) \
           ) \
           AND NOT EXISTS (SELECT 1 FROM payment_allocations WHERE monthly_bill_id = monthly_membership_bills.id) \
           AND NOT EXISTS (SELECT 1 FROM payment_discounts WHERE monthly_bill_id = monthly_membership_bills.id)",
        params![membership_id, from_start],
    )?;
    Ok(deleted)
}

/// The last day covered by any paid or partially-paid bill for the membership.
pub fn latest_paid_bill_end(
    conn: &Connection,
    membership_id: &str,
) -> Result<Option<String>, AppError> {
    conn.query_row(
        "SELECT MAX(period_end) FROM monthly_membership_bills \
         WHERE membership_id=?1 \
           AND (paid_amount > 0 OR discount_amount > 0 \
                OR EXISTS (SELECT 1 FROM payment_allocations WHERE monthly_bill_id = monthly_membership_bills.id) \
                OR EXISTS (SELECT 1 FROM payment_discounts WHERE monthly_bill_id = monthly_membership_bills.id))",
        params![membership_id],
        |r| r.get(0),
    )
    .map_err(Into::into)
}

/// The last day covered by any recorded bill for the membership.
#[allow(dead_code)]
pub fn latest_bill_end(
    conn: &Connection,
    membership_id: &str,
) -> Result<Option<String>, AppError> {
    conn.query_row(
        "SELECT MAX(period_end) FROM monthly_membership_bills WHERE membership_id=?1",
        params![membership_id],
        |r| r.get(0),
    )
    .map_err(Into::into)
}

/// The earliest bill that intersects `[start, end]`, as `(period_start, period_end)`.
pub fn first_overlapping_bill(
    conn: &Connection,
    membership_id: &str,
    start: &str,
    end: &str,
) -> Result<Option<(String, String)>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT period_start, period_end FROM monthly_membership_bills \
         WHERE membership_id=?1 AND NOT (period_end < ?2 OR period_start > ?3) \
         ORDER BY period_start ASC, period_end ASC LIMIT 1",
    )?;
    let mut rows = stmt.query(params![membership_id, start, end])?;
    if let Some(row) = rows.next()? {
        Ok(Some((row.get(0)?, row.get(1)?)))
    } else {
        Ok(None)
    }
}

pub fn set_bill_paid(
    conn: &Connection,
    bill_id: &str,
    paid: i64,
    status: &str,
    now: &str,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE monthly_membership_bills SET paid_amount=?2, status=?3, updated_at=?4 WHERE id=?1",
        params![bill_id, paid, status, now],
    )?;
    Ok(())
}

pub fn set_bill_discount(
    conn: &Connection,
    bill_id: &str,
    discount: i64,
    status: &str,
    now: &str,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE monthly_membership_bills SET discount_amount=?2, status=?3, updated_at=?4 WHERE id=?1",
        params![bill_id, discount, status, now],
    )?;
    Ok(())
}

pub fn delete_unreferenced_custom_bill(conn: &Connection, bill_id: &str) -> Result<bool, AppError> {
    let deleted = conn.execute(
        "DELETE FROM monthly_membership_bills \
         WHERE id = ?1 AND coverage_kind = 'custom' AND paid_amount = 0 AND discount_amount = 0 \
           AND NOT EXISTS (SELECT 1 FROM payment_allocations WHERE monthly_bill_id = ?1) \
           AND NOT EXISTS (SELECT 1 FROM payment_discounts WHERE monthly_bill_id = ?1)",
        params![bill_id],
    )?;
    Ok(deleted > 0)
}

pub fn set_membership_fee(
    conn: &Connection,
    membership_id: &str,
    fee: i64,
    now: &str,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE memberships SET agreed_fee=?2, updated_at=?3 WHERE id=?1",
        params![membership_id, fee, now],
    )?;
    Ok(())
}

/// Re-prices a membership's untouched-bill rows when its agreed fee changes.
/// Bills with any cash paid, any discount, or a PAID status keep their
/// historical amounts and are excluded from repricing.
pub fn update_open_bill_expected(
    conn: &Connection,
    membership_id: &str,
    fee: i64,
    now: &str,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE monthly_membership_bills SET expected_amount=?2, updated_at=?3 \
         WHERE membership_id=?1 AND status != 'PAID' AND paid_amount = 0 AND discount_amount = 0",
        params![membership_id, fee, now],
    )?;
    Ok(())
}

pub fn get_bill(conn: &Connection, bill_id: &str) -> Result<Option<MonthlyBill>, AppError> {
    conn.query_row(
        "SELECT id, membership_id, member_id, membership_plan_id, billing_period, period_start, \
         period_end, due_date, expected_amount, paid_amount, discount_amount, status, \
         coverage_kind, created_at, updated_at FROM monthly_membership_bills WHERE id=?1",
        params![bill_id],
        row_to_bill,
    ).optional().map_err(Into::into)
}

pub fn create_payment_discount(
    conn: &Connection,
    payment_id: &str,
    bill_id: &str,
    member_id: &str,
    amount: i64,
    now: &str,
) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO payment_discounts (id, payment_id, monthly_bill_id, member_id, amount, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            uuid::Uuid::new_v4().to_string(),
            payment_id,
            bill_id,
            member_id,
            amount,
            now
        ],
    )?;
    Ok(())
}

pub fn list_payment_discounts(
    conn: &Connection,
    payment_id: &str,
) -> Result<Vec<(String, i64)>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT monthly_bill_id, amount FROM payment_discounts WHERE payment_id=?1",
    )?;
    let rows = stmt
        .query_map(params![payment_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn delete_payment_discounts_for_payment(
    conn: &Connection,
    payment_id: &str,
) -> Result<(), AppError> {
    conn.execute(
        "DELETE FROM payment_discounts WHERE payment_id = ?1",
        params![payment_id],
    )?;
    Ok(())
}

pub fn create_bill_allocation(
    conn: &Connection,
    payment_id: &str,
    bill_id: &str,
    plan_id: &str,
    start: &str,
    end: &str,
    amount: i64,
    now: &str,
) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO payment_allocations (id,payment_id,membership_plan_id,membership_start_date,\
        membership_expiry_date,amount,created_at,monthly_bill_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            uuid::Uuid::new_v4().to_string(),
            payment_id,
            plan_id,
            start,
            end,
            amount,
            now,
            bill_id
        ],
    )?;
    Ok(())
}

pub fn list_payment_allocations(
    conn: &Connection,
    payment_id: &str,
) -> Result<Vec<(String, String, String, i64)>, AppError> {
    let mut stmt = conn.prepare("SELECT b.billing_period,b.period_start,b.period_end,a.amount FROM payment_allocations a \
        JOIN monthly_membership_bills b ON b.id=a.monthly_bill_id WHERE a.payment_id=?1 ORDER BY b.period_start")?;
    let rows = stmt
        .query_map(params![payment_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn list_payment_bill_allocations(
    conn: &Connection,
    payment_id: &str,
) -> Result<Vec<(String, i64, i64)>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT b.id,b.paid_amount,a.amount FROM payment_allocations a \
        JOIN monthly_membership_bills b ON b.id=a.monthly_bill_id WHERE a.payment_id=?1",
    )?;
    let rows = stmt
        .query_map(params![payment_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn total_outstanding(conn: &Connection) -> Result<i64, AppError> {
    let postpaid =
        crate::repositories::settings_repository::get_billing_settings(conn).timing == "postpaid";
    if postpaid {
        let today = crate::utils::dates::today_iso();
        // Effective due date depends on the current timing, not the timing that
        // was active when the row was created. Postpaid bills are due at the
        // end of their coverage period.
        return Ok(conn.query_row(
            "SELECT COALESCE(SUM(expected_amount-paid_amount-discount_amount),0) \
             FROM monthly_membership_bills WHERE period_end <= ?1",
            params![today],
            |r| r.get(0),
        )?);
    }
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(expected_amount-paid_amount-discount_amount),0) \
         FROM monthly_membership_bills",
        [],
        |r| r.get(0),
    )?)
}

fn row_to_membership(row: &rusqlite::Row<'_>) -> Result<Membership, rusqlite::Error> {
    Ok(Membership {
        id: row.get(0)?,
        member_id: row.get(1)?,
        membership_plan_id: row.get(2)?,
        enrollment_date: row.get(3)?,
        billing_start_date: row.get(4)?,
        agreed_fee: row.get(5)?,
        status: row.get(6)?,
        status_changed_at: row.get(7)?,
        ended_at: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        billing_cycle_days: row.get(11)?,
    })
}

fn row_to_bill(row: &rusqlite::Row<'_>) -> Result<MonthlyBill, rusqlite::Error> {
    Ok(MonthlyBill {
        id: row.get(0)?,
        membership_id: row.get(1)?,
        member_id: row.get(2)?,
        membership_plan_id: row.get(3)?,
        billing_period: row.get(4)?,
        period_start: row.get(5)?,
        period_end: row.get(6)?,
        due_date: row.get(7)?,
        expected_amount: row.get(8)?,
        paid_amount: row.get(9)?,
        discount_amount: row.get(10)?,
        status: row.get(11)?,
        coverage_kind: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}
