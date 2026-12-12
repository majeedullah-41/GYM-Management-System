use chrono::{Datelike, Local};
use rusqlite::{params, Connection};

use crate::dto::dashboard::{DashboardSummary, ExpiringMember};
use crate::dto::member::MemberResponse;
use crate::errors::AppError;
use crate::repositories::{expense_repository, member_repository, payment_repository};

pub fn get_dashboard_summary(conn: &Connection) -> Result<DashboardSummary, AppError> {
    let today = Local::now().date_naive();
    let today_str = today.format("%Y-%m-%d").to_string();

    let month_start = today
        .with_day(1)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string();
    let month_end = {
        let y = today.year();
        let m = today.month();
        let last_day = if m == 12 {
            chrono::NaiveDate::from_ymd_opt(y + 1, 1, 1)
        } else {
            chrono::NaiveDate::from_ymd_opt(y, m + 1, 1)
        }
        .unwrap()
        .pred_opt()
        .unwrap();
        last_day.format("%Y-%m-%d").to_string()
    };

    let total_members: i64 = conn.query_row(
        "SELECT COUNT(*) FROM members WHERE is_archived = 0 AND deleted_at IS NULL",
        [],
        |row| row.get(0),
    )?;

    let all_members = member_repository::list(conn, "", false)?;
    for member in &all_members {
        crate::services::billing_service::ensure_monthly_billing_generated(conn, &member.id)?;
    }

    let mut active_members: i64 = 0;
    let mut expiring_soon: i64 = 0;
    let mut expired_members: i64 = 0;
    let mut expiring_members_list: Vec<ExpiringMember> = Vec::new();

    for member in &all_members {
        let billing = crate::services::billing_service::get_billing_summary(conn, &member.id)?;
        let outstanding = billing.total_outstanding;
        let status = crate::services::member_service::status_from_billing(
            billing.coverage_end.as_deref(),
            billing.membership_status.as_deref(),
        );
        match status.as_deref() {
            Some("active") => active_members += 1,
            Some("expiring") => {
                expiring_soon += 1;
                if let Some(ref expiry_str) = billing.coverage_end {
                    if let Ok(expiry) = chrono::NaiveDate::parse_from_str(expiry_str, "%Y-%m-%d") {
                        let days = (expiry - today).num_days();
                        expiring_members_list.push(ExpiringMember {
                            id: member.id.clone(),
                            member_number: member.member_number.clone(),
                            full_name: crate::utils::formatting::capitalize_name(&member.full_name),
                            plan_name: billing
                                .plan_name
                                .clone()
                                .map(|v| crate::utils::formatting::capitalize_name(&v)),
                            membership_expiry_date: billing.coverage_end.clone(),
                            days_remaining: days,
                            outstanding,
                        });
                    }
                }
            }
            Some("expired") => expired_members += 1,
            _ => {}
        }
    }

    expiring_members_list.sort_by(|a, b| a.days_remaining.cmp(&b.days_remaining));

    let today_revenue: i64 = conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM payments WHERE payment_date = ?1 AND is_voided=0",
        params![today_str],
        |row| row.get(0),
    )?;

    let month_revenue: i64 = conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM payments WHERE payment_date >= ?1 AND payment_date <= ?2 AND is_voided=0",
        params![month_start, month_end],
        |row| row.get(0),
    )?;

    // Preserve historical collected admission fees even after permanent member deletion.
    let today_admission_revenue: i64 = conn.query_row(
        "SELECT COALESCE(SUM(admission_fee), 0) FROM members \
         WHERE admission_fee IS NOT NULL AND admission_fee > 0 \
           AND COALESCE(admission_date, date(created_at, 'localtime')) = ?1",
        params![today_str],
        |row| row.get(0),
    )?;

    let month_admission_revenue: i64 = conn.query_row(
        "SELECT COALESCE(SUM(admission_fee), 0) FROM members \
         WHERE admission_fee IS NOT NULL AND admission_fee > 0 \
           AND COALESCE(admission_date, date(created_at, 'localtime')) >= ?1 \
           AND COALESCE(admission_date, date(created_at, 'localtime')) <= ?2",
        params![month_start, month_end],
        |row| row.get(0),
    )?;

    let month_new_admissions: i64 = conn.query_row(
        "SELECT COUNT(*) FROM members \
         WHERE deleted_at IS NULL \
           AND COALESCE(admission_date, date(created_at, 'localtime')) >= ?1 \
           AND COALESCE(admission_date, date(created_at, 'localtime')) <= ?2",
        params![month_start, month_end],
        |row| row.get(0),
    )?;

    let month_expenses = expense_repository::total_by_date_range(conn, &month_start, &month_end)?;

    let recent_payments_raw = payment_repository::list(conn, "", None, None, None, None, None)?;
    let recent_limit = recent_payments_raw.into_iter().take(5);
    let mut recent_payments = Vec::new();
    for p in recent_limit {
        let resp = crate::services::payment_service::resolve_single(conn, p)?;
        recent_payments.push(resp);
    }

    let recent_members_raw: Vec<MemberResponse> = all_members
        .iter()
        .take(5)
        .map(|m| {
            let billing = crate::services::billing_service::get_billing_summary(conn, &m.id)?;
            let outstanding = billing.total_outstanding;
            let status = crate::services::member_service::status_from_billing(
                billing.coverage_end.as_deref(),
                billing.membership_status.as_deref(),
            )
            .unwrap_or_else(|| "expired".to_string());
            Ok(MemberResponse {
                id: m.id.clone(),
                member_number: m.member_number.clone(),
                full_name: crate::utils::formatting::capitalize_name(&m.full_name),
                father_name: m.father_name.as_ref().map(|v| crate::utils::formatting::capitalize_name(v)),
                phone: m.phone.clone(),
                cnic: m.cnic.clone(),
                address: m.address.clone(),
                date_of_birth: m.date_of_birth.clone(),
                gender: m.gender.clone(),
                blood_group: m.blood_group.clone(),
                notes: m.notes.clone(),
                is_archived: m.is_archived,
                admission_date: m.admission_date.clone(),
                admission_fee: m.admission_fee,
                membership_plan_id: m.membership_plan_id.clone(),
                membership_plan_name: billing.plan_name.map(|v| crate::utils::formatting::capitalize_name(&v)),
                membership_start_date: billing.enrollment_date,
                membership_expiry_date: billing.coverage_end,
                membership_status: Some(status),
                monthly_fee: (billing.monthly_fee > 0).then_some(billing.monthly_fee),
                outstanding_balance: outstanding,
                days_since_last_payment: billing.days_since_last_payment,
                days_left: billing.days_left,
                is_paid: outstanding <= 0,
                created_at: m.created_at.clone(),
                updated_at: m.updated_at.clone(),
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;

    let total_outstanding = crate::repositories::billing_repository::total_outstanding(conn)?;

    // Supplement & Inventory metrics
    let (month_supplement_sales, month_supplement_profit): (i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(total_amount), 0), COALESCE(SUM(total_amount - (quantity * cost_price)), 0) \
         FROM supplement_sales WHERE sale_date >= ?1 AND sale_date <= ?2",
        params![month_start, month_end],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;

    let supp_summary = crate::repositories::supplement_repository::get_summary(conn)?;

    let all_supp_items = crate::repositories::supplement_repository::list_items(conn, "", None, true)?;
    let mut low_stock_items: Vec<crate::dto::supplement::ItemResponse> = all_supp_items
        .into_iter()
        .map(crate::dto::supplement::ItemResponse::from_item)
        .filter(|i| i.stock_status == "low_stock" || i.stock_status == "out_of_stock")
        .collect();
    low_stock_items.sort_by_key(|i| i.stock_quantity);
    low_stock_items.truncate(5);

    let mut recent_supplement_sales =
        crate::repositories::supplement_repository::list_sales(conn, "", None, None, None, None)?;
    recent_supplement_sales.truncate(5);

    Ok(DashboardSummary {
        total_members,
        active_members,
        expiring_soon,
        expired_members,
        today_revenue: today_revenue + today_admission_revenue,
        month_revenue,
        today_admission_revenue,
        month_admission_revenue,
        month_new_admissions,
        month_expenses,
        month_net_income: (month_revenue + month_admission_revenue + month_supplement_sales)
            - month_expenses,
        total_outstanding,
        month_supplement_sales,
        month_supplement_profit,
        total_supplier_dues: supp_summary.total_supplier_dues,
        suppliers_with_dues: supp_summary.suppliers_with_dues,
        low_stock_count: supp_summary.low_stock_count,
        out_of_stock_count: supp_summary.out_of_stock_count,
        low_stock_items,
        recent_supplement_sales,
        recent_payments,
        recent_members: recent_members_raw,
        expiring_members: expiring_members_list,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::migrations;

    fn test_db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        migrations::run_migrations(&mut conn).unwrap();
        conn
    }

    #[test]
    fn should_return_empty_dashboard() {
        let conn = test_db();
        let summary = get_dashboard_summary(&conn).unwrap();
        assert_eq!(summary.total_members, 0);
        assert_eq!(summary.today_revenue, 0);
        assert_eq!(summary.month_expenses, 0);
        assert_eq!(summary.total_outstanding, 0);
        assert!(summary.recent_payments.is_empty());
        assert!(summary.recent_members.is_empty());
        assert!(summary.expiring_members.is_empty());
    }

    #[test]
    fn should_count_members() {
        let conn = test_db();
        let now = crate::utils::dates::now_iso8601();
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 0, ?4, ?5)",
            params!["m1", "GYM-000001", "Ahmad", now, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 1, ?4, ?5)",
            params!["m2", "GYM-000002", "Archived", now, now],
        )
        .unwrap();

        let summary = get_dashboard_summary(&conn).unwrap();
        assert_eq!(summary.total_members, 1);
    }

    #[test]
    fn should_calculate_revenue() {
        let conn = test_db();
        let now = crate::utils::dates::now_iso8601();
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();

        let member_id = "m1";
        let plan_id = "p1";
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 0, ?4, ?5)",
            params![member_id, "GYM-000001", "Ahmad", now, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, is_active, created_at, updated_at) \
             VALUES (?1, ?2, 30, 2000, 1, ?3, ?4)",
            params![plan_id, "Monthly", now, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO payments (id, receipt_number, member_id, amount, payment_method, \
             payment_date, membership_plan_id, membership_start_date, membership_expiry_date, \
             created_at, updated_at) \
             VALUES (?1, ?2, ?3, 2000, 'Cash', ?4, ?5, ?4, '2025-02-15', ?6, ?7)",
            params!["pay1", "RCP-000001", member_id, today, plan_id, now, now],
        )
        .unwrap();

        let summary = get_dashboard_summary(&conn).unwrap();
        assert_eq!(summary.today_revenue, 2000);
    }

    #[test]
    fn should_include_recent_members() {
        let conn = test_db();
        let now = crate::utils::dates::now_iso8601();
        for i in 0..3 {
            conn.execute(
                "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, 0, ?4, ?5)",
                params![format!("m{}", i), format!("GYM-{:06}", i + 1), format!("Member {}", i), now, now],
            )
            .unwrap();
        }

        let summary = get_dashboard_summary(&conn).unwrap();
        assert_eq!(summary.recent_members.len(), 3);
    }

    #[test]
    fn should_populate_expiring_members() {
        let conn = test_db();
        let now = crate::utils::dates::now_iso8601();
        let today = Local::now().date_naive();
        let billing_start = (today - chrono::Duration::days(26))
            .format("%Y-%m-%d")
            .to_string();

        let member_id = "m1";
        let plan_id = "p1";
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 0, ?4, ?5)",
            params![member_id, "GYM-000001", "Ahmad", now, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, is_active, created_at, updated_at) \
             VALUES (?1, ?2, 30, 2000, 1, ?3, ?4)",
            params![plan_id, "Monthly", now, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO memberships (id, member_id, membership_plan_id, enrollment_date, \
             billing_start_date, agreed_fee, status, status_changed_at, ended_at, created_at, \
             updated_at, billing_cycle_days) \
             VALUES (?1, ?2, ?3, ?4, ?4, 2000, 'active', ?5, NULL, ?5, ?5, 30)",
            params!["ms1", member_id, plan_id, billing_start, now],
        )
        .unwrap();

        let summary = get_dashboard_summary(&conn).unwrap();
        assert_eq!(summary.expiring_members.len(), 1);
        assert_eq!(summary.expiring_members[0].days_remaining, 3);
        assert_eq!(summary.expiring_members[0].full_name, "Ahmad");
    }

    #[test]
    fn should_populate_recent_payments() {
        let conn = test_db();
        let now = crate::utils::dates::now_iso8601();
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();

        let member_id = "m1";
        let plan_id = "p1";
        conn.execute(
            "INSERT INTO members (id, member_number, full_name, is_archived, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 0, ?4, ?5)",
            params![member_id, "GYM-000001", "Ahmad", now, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO membership_plans (id, name, duration_days, price, is_active, created_at, updated_at) \
             VALUES (?1, ?2, 30, 2000, 1, ?3, ?4)",
            params![plan_id, "Monthly", now, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO payments (id, receipt_number, member_id, amount, payment_method, \
             payment_date, membership_plan_id, membership_start_date, membership_expiry_date, \
             created_at, updated_at) \
             VALUES (?1, ?2, ?3, 2000, 'Cash', ?4, ?5, ?4, '2025-02-15', ?6, ?7)",
            params!["pay1", "RCP-000001", member_id, today, plan_id, now, now],
        )
        .unwrap();

        let summary = get_dashboard_summary(&conn).unwrap();
        assert_eq!(summary.recent_payments.len(), 1);
    }

    #[test]
    fn should_include_admission_fees_in_dashboard_metrics() {
        let conn = test_db();
        let now = crate::utils::dates::now_iso8601();
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();

        conn.execute(
            "INSERT INTO members (id, member_number, full_name, admission_fee, admission_date, is_archived, created_at, updated_at) \
             VALUES ('m1', 'GYM-000001', 'Ali', 2000, ?1, 0, ?2, ?2)",
            params![today, now],
        )
        .unwrap();

        let summary = get_dashboard_summary(&conn).unwrap();
        assert_eq!(summary.today_admission_revenue, 2000);
        assert_eq!(summary.month_admission_revenue, 2000);
        assert_eq!(summary.month_new_admissions, 1);
        assert_eq!(summary.today_revenue, 2000);
        assert_eq!(summary.month_net_income, 2000);
        assert_eq!(summary.total_outstanding, 0);
    }
}
