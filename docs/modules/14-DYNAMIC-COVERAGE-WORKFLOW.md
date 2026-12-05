# 14 — DYNAMIC COVERAGE & POSTPAID BILLING WORKFLOW

**Module:** Dynamic Coverage / Billing Timing
**Priority:** P1
**Status:** Implemented (backend + frontend)
**Depends On:** Members, Payments, Membership Plans, Receipts, Settings
**Supersedes (UI):** the "Pay Upcoming Periods" advance card

---

# 1. Purpose

Gyms usually collect a member's fee at the end of the covered period (or at the
start of the next month) instead of demanding it at the start of the period.
Members may also pay before their membership expires.

To support this, a payment uses an explicit, operator-chosen coverage window
(from date → to date) with a day-prorated amount. This is **not** the old
"advance" flow: there is no forced "upcoming period" calculation and the
operator controls the exact coverage dates.

---

# 2. Billing timing (per-gym setting)

Setting key: `billing_timing`
Values: `prepaid` | `postpaid`
Default: `postpaid`

- **Prepaid (legacy):** a period's fee is due on its **start** date. The
  in-progress period counts as outstanding until paid.
- **Postpaid (new):** a period's fee is due on its **end** date. The
  in-progress period is shown as `CURRENT` but is **not** counted as
  outstanding/overdue until the period ends.

Existing payments and bills are never rewritten. Only their interpretation
under the selected timing changes. The setting is configurable because the two
workflows must coexist for different gyms.

---

# 3. Dynamic coverage payment

The receptionist records a payment by choosing:

- **From date** — default = first uncovered day (`latest bill period_end + 1`);
  if the member has no coverage yet, the payment date.
- **To date** — default = From + plan cycle days − 1.
- Payment method, payment date, and an optional note.

## 3.1 Amount (pro-rata)

```
days   = (to - from) + 1
rate   = agreed_fee / billing_cycle_days
amount = round(rate * days)   // nearest rupee, minimum 1
```

The backend computes the authoritative amount. The frontend only previews it.

## 3.2 Coverage rules

- Coverage must **never overlap** an existing paid or unpaid bill for the same
  membership. An overlapping request is rejected and the next free start date
  is suggested.
- Expiry is driven by the chosen `to` date. The system never auto-shortens an
  existing expiry.
- One payment creates exactly one coverage bill (`coverage_kind = 'custom'`),
  one allocation, and one receipt.
- Historical amounts and receipts are immutable.

## 3.3 After a custom window

Regular plan cycles continue from the last recorded bill's `period_end + 1`,
so a custom window shifts the cycle baseline instead of creating overlapping
periods.

---

# 4. Payment-day metrics

Shown on the member detail panel and in the Record Payment modal:

- **Days since last payment** — `today - latest non-voided payment_date`.
- **Days left** — `paid_through - today` (negative means "expired N days ago").
- **Paid through** — the last fully-paid coverage end date.
- Current period start/end for context.

These are derived on read and never stored.

---

# 5. Data model changes

- `settings`: new key `billing_timing`.
- `monthly_membership_bills`:
  - new column `coverage_kind TEXT NOT NULL DEFAULT 'cycle'`
    (`'cycle' | 'custom'`);
  - `billing_period` length check relaxed and the unique key changed to
    `(membership_id, period_start, period_end)` so arbitrary coverage windows
    can coexist.
- No destructive changes to existing rows; no retroactive recalculation.

---

# 6. Out of scope / unchanged

- Existing advance backend commands remain for backward compatibility but are
  no longer surfaced in the UI.
- No retroactive rewrite of already-recorded payments, bills, or receipts.
- Reports, dashboard, and finances keep using the same underlying ledger; only
  the due/overdue interpretation changes with `billing_timing`.

---

# 7. Acceptance checklist

- [x] Postpaid setting toggles due-date behavior; the in-progress month is not
      flagged overdue.
- [x] Custom from/to payment previews and saves a day-prorated amount.
- [x] Overlapping coverage windows are blocked with a helpful message.
- [x] Member detail and payment modal show days-since-last-payment and
      days-left.
- [x] One payment creates exactly one receipt.
- [x] Existing ledger rows are never rewritten; changing billing timing only
      changes how existing balances are interpreted for collection.
- [x] Regular cycles continue correctly after a custom window.
