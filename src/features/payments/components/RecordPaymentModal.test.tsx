import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ToastProvider } from "../../../components/feedback/ToastProvider";
import { RecordPaymentModal } from "./RecordPaymentModal";
import type {
  CustomCoveragePreview,
  PaymentSummary,
  PaymentResponse,
} from "../../../lib/api/payments";
import type { MemberResponse } from "../../../lib/api/members";
import type { PlanResponse } from "../../../lib/api/membership-plans";

const mocks = vi.hoisted(() => ({
  createPayment: vi.fn(),
  createCustomPayment: vi.fn(),
  previewCustomPayment: vi.fn(),
  getPaymentSummary: vi.fn(),
  listMemberPayments: vi.fn(),
  listMembers: vi.fn(),
  listActivePlans: vi.fn(),
  getPaymentFormSettings: vi.fn(),
}));

vi.mock("../../../lib/api/payments", () => ({
  createPayment: mocks.createPayment,
  createCustomPayment: mocks.createCustomPayment,
  previewCustomPayment: mocks.previewCustomPayment,
  getPaymentSummary: mocks.getPaymentSummary,
  listMemberPayments: mocks.listMemberPayments,
  PAYMENT_METHODS: ["Cash", "Bank Transfer", "Card", "Other"],
}));

vi.mock("../../../lib/api/members", () => ({
  listMembers: mocks.listMembers,
}));

vi.mock("../../../lib/api/membership-plans", () => ({
  listActivePlans: mocks.listActivePlans,
}));

vi.mock("../../../lib/api/settings", () => ({
  getPaymentFormSettings: mocks.getPaymentFormSettings,
}));

vi.mock("../../receipts/components/ReceiptPreview", () => ({
  ReceiptPreview: () => null,
}));

const mockMember: MemberResponse = {
  id: "member-1",
  member_number: "GYM-000001",
  full_name: "Ahmad Khan",
  father_name: null,
  gender: "Male",
  phone: "03001234567",
  cnic: null,
  address: null,
  date_of_birth: null,
  blood_group: null,
  notes: null,
  is_archived: false,
  admission_date: "2026-06-25",
  admission_fee: null,
  membership_plan_id: "plan-1",
  membership_plan_name: "Monthly Plan",
  membership_start_date: "2026-06-25",
  membership_expiry_date: null,
  membership_status: "active",
  monthly_fee: 1000,
  outstanding_balance: 4000,
  days_since_last_payment: null,
  days_left: null,
  is_paid: false,
  created_at: "2026-06-25T10:00:00Z",
  updated_at: "2026-06-25T10:00:00Z",
};

const mockPlan: PlanResponse = {
  id: "plan-1",
  name: "Monthly Plan",
  price: 1000,
  duration_days: 30,
  description: null,
  is_active: true,
  member_count: 1,
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
};

const today = "2026-12-05";

const mockSummaryWithPastDuesAndCurrent: PaymentSummary = {
  plan_price: 1000,
  back_due: 3000,
  new_period_due: 1000,
  previously_paid: 0,
  outstanding: 4000,
  is_first_payment: false,
  membership_start_date: "2026-06-25",
  membership_expiry_date: null,
  previous_dues: 3000,
  current_month_fee: 1000,
  paid_through: null,
  coverage_end: "2026-10-24",
  last_payment_date: null,
  days_since_last_payment: null,
  days_left: 0,
  billing_timing: "postpaid",
  bills: [
    {
      id: "bill-past-1",
      membership_id: "ms-1",
      membership_plan_id: "plan-1",
      billing_period: "2026-06",
      period_start: "2026-06-25",
      period_end: "2026-07-24",
      due_date: "2026-07-24",
      expected_amount: 1000,
      paid_amount: 0,
      discount_amount: 0,
      remaining_amount: 1000,
      status: "DUE",
      coverage_kind: "cycle",
    },
    {
      id: "bill-past-2",
      membership_id: "ms-1",
      membership_plan_id: "plan-1",
      billing_period: "2026-07",
      period_start: "2026-07-25",
      period_end: "2026-08-24",
      due_date: "2026-08-24",
      expected_amount: 1000,
      paid_amount: 0,
      discount_amount: 0,
      remaining_amount: 1000,
      status: "DUE",
      coverage_kind: "cycle",
    },
    {
      id: "bill-past-3",
      membership_id: "ms-1",
      membership_plan_id: "plan-1",
      billing_period: "2026-08",
      period_start: "2026-08-25",
      period_end: "2026-09-24",
      due_date: "2026-09-24",
      expected_amount: 1000,
      paid_amount: 0,
      discount_amount: 0,
      remaining_amount: 1000,
      status: "DUE",
      coverage_kind: "cycle",
    },
    {
      id: "bill-current",
      membership_id: "ms-1",
      membership_plan_id: "plan-1",
      billing_period: "2026-09",
      period_start: "2026-09-25",
      period_end: "2026-10-24",
      due_date: "2026-10-24",
      expected_amount: 1000,
      paid_amount: 0,
      discount_amount: 0,
      remaining_amount: 1000,
      status: "CURRENT",
      coverage_kind: "cycle",
    },
  ],
};

const mockSummaryFullyPaid: PaymentSummary = {
  plan_price: 1000,
  back_due: 0,
  new_period_due: 0,
  previously_paid: 1000,
  outstanding: 0,
  is_first_payment: false,
  membership_start_date: "2026-08-25",
  membership_expiry_date: null,
  previous_dues: 0,
  current_month_fee: 0,
  paid_through: "2026-10-23",
  coverage_end: "2026-10-23",
  last_payment_date: "2026-09-24",
  days_since_last_payment: 70,
  days_left: -41,
  billing_timing: "postpaid",
  bills: [
    {
      id: "bill-paid-1",
      membership_id: "ms-1",
      membership_plan_id: "plan-1",
      billing_period: "2026-08",
      period_start: "2026-08-25",
      period_end: "2026-09-23",
      due_date: "2026-09-23",
      expected_amount: 1000,
      paid_amount: 1000,
      discount_amount: 0,
      remaining_amount: 0,
      status: "PAID",
      coverage_kind: "cycle",
    },
    {
      id: "bill-paid-2",
      membership_id: "ms-1",
      membership_plan_id: "plan-1",
      billing_period: "2026-09",
      period_start: "2026-09-24",
      period_end: "2026-10-23",
      due_date: "2026-10-23",
      expected_amount: 1000,
      paid_amount: 1000,
      discount_amount: 0,
      remaining_amount: 0,
      status: "PAID",
      coverage_kind: "cycle",
    },
  ],
};

function makeCustomPreview(
  overrides: Partial<CustomCoveragePreview> = {},
): CustomCoveragePreview {
  return {
    member_id: "member-1",
    membership_plan_id: "plan-1",
    plan_name: "Monthly Plan",
    agreed_fee: 1000,
    billing_cycle_days: 30,
    from_date: "2026-10-24",
    to_date: "2026-11-22",
    days: 30,
    amount: 1000,
    next_start_date: "2026-11-23",
    overlaps: false,
    error: null,
    ...overrides,
  };
}

describe("RecordPaymentModal period selection", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 11, 5, 12, 0, 0));
    vi.clearAllMocks();
    mocks.listMembers.mockResolvedValue([mockMember]);
    mocks.listActivePlans.mockResolvedValue([mockPlan]);
    mocks.listMemberPayments.mockResolvedValue([]);
    mocks.getPaymentFormSettings.mockResolvedValue({
      visible_fields: ["amount", "method", "date", "summary", "notes"],
    });
    mocks.getPaymentSummary.mockResolvedValue(mockSummaryWithPastDuesAndCurrent);
    mocks.previewCustomPayment.mockResolvedValue(makeCustomPreview());
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("defaults to selecting all ended postpaid periods when past dues exist", async () => {
    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    // Outstanding due shows Rs. 4,000
    expect(
      (await screen.findAllByText("Rs. 4,000", {}, { timeout: 5000 })).length,
    ).toBeGreaterThan(0);

    // All ended periods are due under postpaid billing (1 upcoming period is also listed).
    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    expect(amountInput.value).toBe("4000");
    expect(screen.getByText(/Selected Total \(4 of 5 periods\)/)).toBeInTheDocument();
  });

  it("pays all ended postpaid periods on submit", async () => {
    const user = userEvent.setup();
    const onRecorded = vi.fn();
    const fakePayment: PaymentResponse = {
      id: "pay-new",
      receipt_number: "RCP-000007",
      member_id: "member-1",
      member_name: "Ahmad Khan",
      member_number: "GYM-000001",
      amount: 1000,
      discount_amount: 0,
      payment_method: "Cash",
      payment_date: today,
      membership_plan_id: "plan-1",
      membership_plan_name: "Monthly Plan",
      membership_start_date: today,
      membership_expiry_date: "2026-10-24",
      payment_month: null,
      description: null,
      reference: null,
      notes: null,
      is_voided: false,
      voided_at: null,
      void_reason: null,
      created_at: new Date().toISOString(),
      updated_at: new Date().toISOString(),
      allocations: [],
    };
    mocks.createPayment.mockResolvedValue(fakePayment);

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={onRecorded}
        />
      </ToastProvider>,
    );

    await screen.findAllByText("Rs. 4,000");

    // Click Record Payment button
    const recordBtn = screen.getByRole("button", { name: /^record payment$/i });
    await user.click(recordBtn);

    // Verify createPayment received every ended period.
    expect(mocks.createPayment).toHaveBeenCalledTimes(1);
    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        member_id: "member-1",
        membership_plan_id: "plan-1",
        amount: 4000,
        bill_ids: ["bill-past-1", "bill-past-2", "bill-past-3", "bill-current"],
      }),
    );
  });

  it("allows selecting all periods using the select-all checkbox to charge past dues too", async () => {
    vi.setSystemTime(new Date(2026, 9, 24, 12, 0, 0));
    const user = userEvent.setup();
    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    await screen.findAllByText("Rs. 4,000");

    // All 4 ended periods start selected (with 1 upcoming unchecked); clicking select-all includes the upcoming row too.
    await user.click(screen.getByTitle(/select all/i));

    // Amount input should now update to 5000 (4 due + 1 upcoming)
    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    expect(amountInput.value).toBe("5000");

    // Submit payment
    mocks.createPayment.mockResolvedValue({ id: "pay-all" });
    const recordBtn = screen.getByRole("button", { name: /^record payment$/i });
    await user.click(recordBtn);

    // Verify createPayment received all 5 period IDs
    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        amount: 5000,
        bill_ids: [
          "bill-past-1",
          "bill-past-2",
          "bill-past-3",
          "bill-current",
          "upcoming:2026-10-25:2026-11-23",
        ],
      }),
    );
  });

  it("only pays marked periods when individual checkboxes are toggled", async () => {
    const user = userEvent.setup();
    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    await screen.findAllByText("Rs. 4,000");

    // All ended periods start selected; unmark the 2026-06 period.
    const pastRow = screen.getByText(/25 Jun 2026 to 24 Jul 2026/i);
    await user.click(pastRow);

    // Amount should now be 3000 (three marked periods)
    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    expect(amountInput.value).toBe("3000");

    // Submit payment
    mocks.createPayment.mockResolvedValue({ id: "pay-three" });
    const recordBtn = screen.getByRole("button", { name: /^record payment$/i });
    await user.click(recordBtn);

    // Verify createPayment received only the marked periods
    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        amount: 3000,
        bill_ids: ["bill-past-2", "bill-past-3", "bill-current"],
      }),
    );
  });

  it("does not preview custom coverage until the user enables it", async () => {
    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    await screen.findAllByText("Rs. 4,000");

    expect(screen.getByText("Need custom dates / partial days?")).toBeInTheDocument();
    expect(mocks.previewCustomPayment).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: /^record payment$/i })).toBeEnabled();
  });

  it("allows selecting current and adding upcoming periods under postpaid mode", async () => {
    vi.setSystemTime(new Date(2026, 11, 10, 12, 0, 0));
    const user = userEvent.setup();
    const postpaidCurrentSummary: PaymentSummary = {
      ...mockSummaryFullyPaid,
      coverage_end: "2027-01-05",
      days_left: 31,
      bills: [
        {
          id: "bill-current-running",
          membership_id: "ms-1",
          membership_plan_id: "plan-1",
          billing_period: "2026-12",
          period_start: "2026-12-07",
          period_end: "2027-01-05",
          due_date: "2027-01-05",
          expected_amount: 1000,
          paid_amount: 0,
          discount_amount: 0,
          remaining_amount: 1000,
          status: "CURRENT",
          coverage_kind: "cycle",
        },
      ],
    };
    mocks.getPaymentSummary.mockResolvedValue(postpaidCurrentSummary);
    mocks.createPayment.mockResolvedValue({ id: "pay-ahead" } as PaymentResponse);

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    const currentPeriodCell = await screen.findByText(/7 Dec 2026 to 5 Jan 2027/i);
    const currentRow = currentPeriodCell.closest("tr");
    expect(currentRow).not.toBeNull();
    expect(within(currentRow!).getAllByText("Current").length).toBeGreaterThan(0);

    const upcomingPeriodCell = screen.getByText(/6 Jan 2027 to 4 Feb 2027/i);
    const upcomingRow = upcomingPeriodCell.closest("tr");
    expect(upcomingRow).not.toBeNull();
    expect(within(upcomingRow!).getByText("Upcoming")).toBeInTheDocument();

    expect(screen.getByText(/Selected Total \(0 of 2 periods\)/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /add upcoming period/i }));
    expect(screen.getByText(/5 Feb 2027 to 6 Mar 2027/i)).toBeInTheDocument();

    await user.click(screen.getByText(/7 Dec 2026 to 5 Jan 2027/i));
    await user.click(screen.getByText(/6 Jan 2027 to 4 Feb 2027/i));
    await user.click(screen.getByText(/5 Feb 2027 to 6 Mar 2027/i));

    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    expect(amountInput.value).toBe("3000");

    await user.click(screen.getByRole("button", { name: /^record payment$/i }));
    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        amount: 3000,
        bill_ids: [
          "bill-current-running",
          "upcoming:2027-01-06:2027-02-04",
          "upcoming:2027-02-05:2027-03-06",
        ],
      }),
    );
  });

  it("previews a prorated custom window and records the coverage payment", async () => {
    const user = userEvent.setup();
    mocks.getPaymentSummary.mockResolvedValue(mockSummaryFullyPaid);
    mocks.createCustomPayment.mockResolvedValue({
      id: "pay-custom",
      receipt_number: "RCP-000009",
      amount: 1000,
    } as PaymentResponse);

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    await screen.findByText("Need custom dates / partial days?");
    await user.click(screen.getByRole("button", { name: /need custom dates \/ partial days\?/i }));

    expect(await screen.findByText("30 of 30")).toBeInTheDocument();
    expect(mocks.previewCustomPayment).toHaveBeenCalledWith(
      "member-1",
      "2026-10-24",
      "2026-11-22",
    );

    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    expect(amountInput.value).toBe("1000");
    expect(amountInput).toHaveAttribute("readonly");

    const payButton = await screen.findByRole("button", { name: /Pay Rs\. 1,000/ });
    await user.click(payButton);

    expect(mocks.createCustomPayment).toHaveBeenCalledTimes(1);
    expect(mocks.createCustomPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        member_id: "member-1",
        membership_plan_id: "plan-1",
        from_date: "2026-10-24",
        to_date: "2026-11-22",
        payment_method: "Cash",
        payment_date: today,
      }),
    );
    expect(mocks.createPayment).not.toHaveBeenCalled();
    expect(
      await screen.findByText("Coverage Payment Recorded Successfully"),
    ).toBeInTheDocument();
  });

  it("blocks submission when the custom window overlaps an existing bill", async () => {
    const user = userEvent.setup();
    mocks.getPaymentSummary.mockResolvedValue(mockSummaryFullyPaid);
    mocks.previewCustomPayment.mockResolvedValue(
      makeCustomPreview({
        overlaps: true,
        error: "This window overlaps an existing bill. Next free start is 2026-11-23.",
      }),
    );

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    await screen.findByText("Need custom dates / partial days?");
    await user.click(screen.getByRole("button", { name: /need custom dates \/ partial days\?/i }));

    expect(
      await screen.findByText(
        "This window overlaps an existing bill. Next free start is 2026-11-23.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Pay Rs\. 1,000/ })).toBeDisabled();
    expect(mocks.createCustomPayment).not.toHaveBeenCalled();
    expect(mocks.createPayment).not.toHaveBeenCalled();
  });

  it("initializes custom dates from the earliest untouched unpaid bill's own period_end", async () => {
    const user = userEvent.setup();
    mocks.getPaymentSummary.mockResolvedValue({
      ...mockSummaryFullyPaid,
      billing_cycle_days: 30,
      paid_through: "2026-10-23",
      coverage_end: "2026-10-23",
      bills: [
        ...mockSummaryFullyPaid.bills,
        {
          id: "bill-gap",
          membership_id: "mem-1",
          membership_plan_id: "plan-1",
          billing_period: "2026-10",
          period_start: "2026-10-24",
          period_end: "2026-10-31",
          due_date: "2026-10-31",
          expected_amount: 1000,
          paid_amount: 0,
          discount_amount: 0,
          remaining_amount: 1000,
          status: "DUE",
          coverage_kind: "cycle",
        },
      ],
    });
    mocks.previewCustomPayment.mockResolvedValue(
      makeCustomPreview({
        from_date: "2026-10-24",
        to_date: "2026-10-31",
        days: 8,
      }),
    );

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    await screen.findByText("Need custom dates / partial days?");
    await user.click(screen.getByRole("button", { name: /need custom dates \/ partial days\?/i }));

    expect(screen.getByLabelText("From")).toHaveValue("2026-10-24");
    expect(screen.getByLabelText("To")).toHaveValue("2026-10-31");
  });

  it("starts custom dates after the latest partially paid bill when no untouched unpaid bill exists", async () => {
    const user = userEvent.setup();
    mocks.getPaymentSummary.mockResolvedValue({
      ...mockSummaryFullyPaid,
      billing_cycle_days: 30,
      paid_through: "2026-10-23",
      coverage_end: "2026-10-23",
      bills: [
        ...mockSummaryFullyPaid.bills,
        {
          id: "bill-partial",
          membership_id: "mem-1",
          membership_plan_id: "plan-1",
          billing_period: "2026-10",
          period_start: "2026-10-24",
          period_end: "2026-11-22",
          due_date: "2026-11-22",
          expected_amount: 1000,
          paid_amount: 400,
          discount_amount: 0,
          remaining_amount: 600,
          status: "PARTIALLY_PAID",
          coverage_kind: "cycle",
        },
      ],
    });
    mocks.previewCustomPayment.mockResolvedValue(
      makeCustomPreview({
        from_date: "2026-11-23",
        to_date: "2026-12-22",
        days: 30,
      }),
    );

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    await screen.findByText("Need custom dates / partial days?");
    await user.click(screen.getByRole("button", { name: /need custom dates \/ partial days\?/i }));

    expect(screen.getByLabelText("From")).toHaveValue("2026-11-23");
    expect(screen.getByLabelText("To")).toHaveValue("2026-12-22");
  });

  it("hides regular totals while custom coverage is active and restores the draft on return", async () => {
    const user = userEvent.setup();
    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    expect(await screen.findByText(/Selected Total \(4 of 5 periods\)/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /need custom dates \/ partial days\?/i }));
    expect(screen.queryByText(/Selected Total/)).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /use period table instead/i }));
    expect(screen.getByText(/Selected Total \(4 of 5 periods\)/)).toBeInTheDocument();
  });

  it("gives each row checkbox and discount input an accessible name with its period range", async () => {
    const user = userEvent.setup();
    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    const upcomingCheckbox = await screen.findByRole("checkbox", {
      name: /select period 25 oct 2026 to 23 nov 2026/i,
    });
    expect(upcomingCheckbox).not.toBeChecked();
    await user.click(upcomingCheckbox);

    const upcomingDiscount = screen.getByRole("spinbutton", {
      name: /discount for 25 oct 2026 to 23 nov 2026/i,
    });
    expect(upcomingDiscount).toBeEnabled();
  });

  it("keeps the period picker usable when summary is hidden in settings", async () => {
    const user = userEvent.setup();
    mocks.getPaymentFormSettings.mockResolvedValue({
      visible_fields: ["amount", "payment_method", "payment_date"],
    });
    mocks.getPaymentSummary.mockResolvedValue(mockSummaryFullyPaid);
    mocks.createPayment.mockResolvedValue({ id: "pay-no-summary" } as PaymentResponse);

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    const upcomingCheckbox = await screen.findByRole("checkbox", {
      name: /select period 24 oct 2026 to 22 nov 2026/i,
    });
    expect(screen.queryByText("Outstanding Due")).not.toBeInTheDocument();
    await user.click(upcomingCheckbox);
    await user.click(screen.getByRole("button", { name: /^record payment$/i }));

    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        amount: 1000,
        bill_ids: ["upcoming:2026-10-24:2026-11-22"],
      }),
    );
  });

  it("uses membership billing_cycle_days over edited plan duration_days", async () => {
    mocks.listActivePlans.mockResolvedValue([{ ...mockPlan, duration_days: 35 }]);
    mocks.getPaymentSummary.mockResolvedValue({
      ...mockSummaryFullyPaid,
      billing_cycle_days: 30,
    });

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    expect(await screen.findByText(/24 Oct 2026 to 22 Nov 2026/i)).toBeInTheDocument();
  });

  it("retains the last summary with Retry on refresh failure and reconciles rollover IDs", async () => {
    const user = userEvent.setup();
    mocks.getPaymentSummary
      .mockResolvedValueOnce(mockSummaryFullyPaid)
      .mockRejectedValueOnce(new Error("Temporary database lock"))
      .mockResolvedValueOnce({
        ...mockSummaryFullyPaid,
        bills: [
          ...mockSummaryFullyPaid.bills,
          {
            id: "bill-rolled-over",
            membership_id: "ms-1",
            membership_plan_id: "plan-1",
            billing_period: "2026-10",
            period_start: "2026-10-24",
            period_end: "2026-11-22",
            due_date: "2026-11-22",
            expected_amount: 1000,
            paid_amount: 0,
            discount_amount: 0,
            remaining_amount: 1000,
            status: "CURRENT",
            coverage_kind: "cycle",
          },
        ],
      });
    mocks.createPayment.mockResolvedValue({ id: "pay-reconciled" } as PaymentResponse);

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => { }}
          initialMemberId="member-1"
          onPaymentRecorded={() => { }}
        />
      </ToastProvider>,
    );

    const upcomingCheckbox = await screen.findByRole("checkbox", {
      name: /select period 24 oct 2026 to 22 nov 2026/i,
    });
    await user.click(upcomingCheckbox);
    const discountInput = screen.getByRole("spinbutton", {
      name: /discount for 24 oct 2026 to 22 nov 2026/i,
    });
    await user.type(discountInput, "200");

    // Trigger a refresh by changing payment date -> fails, retains summary, shows Retry
    const dateInput = screen.getByLabelText(/payment date/i);
    fireEvent.change(dateInput, { target: { value: "2026-12-06" } });

    expect(await screen.findByText("Temporary database lock")).toBeInTheDocument();
    expect(screen.getByText(/24 Oct 2026 to 22 Nov 2026/i)).toBeInTheDocument();

    // The retained draft cannot be submitted until the new date's summary is accepted.
    await user.click(screen.getByRole("button", { name: /^record payment$/i }));
    expect(mocks.createPayment).not.toHaveBeenCalled();

    // Retry succeeds with persisted bill ID -> selection & Rs. 200 discount carry over
    await user.click(screen.getByRole("button", { name: /^retry$/i }));
    await user.click(screen.getByRole("button", { name: /^record payment$/i }));

    expect(mocks.getPaymentSummary).toHaveBeenCalledTimes(3);
    expect(mocks.getPaymentSummary).toHaveBeenNthCalledWith(1, "member-1", "plan-1", "2026-12-05");
    expect(mocks.getPaymentSummary).toHaveBeenNthCalledWith(2, "member-1", "plan-1", "2026-12-06");
    expect(mocks.getPaymentSummary).toHaveBeenNthCalledWith(3, "member-1", "plan-1", "2026-12-06");

    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        amount: 800,
        bill_ids: ["bill-rolled-over"],
        discounts: [{ monthly_bill_id: "bill-rolled-over", amount: 200 }],
      }),
    );
  });

  it("drops an upcoming selection when that range is settled on refresh", async () => {
    vi.setSystemTime(new Date(2026, 11, 10, 12, 0, 0));
    const user = userEvent.setup();
    const currentBill: PaymentSummary["bills"][number] = {
      id: "bill-current-running",
      membership_id: "ms-1",
      membership_plan_id: "plan-1",
      billing_period: "2026-12",
      period_start: "2026-12-07",
      period_end: "2027-01-05",
      due_date: "2027-01-05",
      expected_amount: 1000,
      paid_amount: 0,
      discount_amount: 0,
      remaining_amount: 1000,
      status: "CURRENT",
      coverage_kind: "cycle",
    };
    const base: PaymentSummary = {
      ...mockSummaryFullyPaid,
      coverage_end: "2027-01-05",
      bills: [currentBill],
    };
    mocks.getPaymentSummary.mockResolvedValueOnce(base).mockResolvedValueOnce({
      ...base,
      bills: [
        currentBill,
        {
          ...currentBill,
          id: "bill-paid-elsewhere",
          billing_period: "2027-01",
          period_start: "2027-01-06",
          period_end: "2027-02-04",
          due_date: "2027-02-04",
          paid_amount: 1000,
          remaining_amount: 0,
          status: "PAID",
        },
      ],
    });

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    await user.click(await screen.findByText(/6 Jan 2027 to 4 Feb 2027/i));
    expect(screen.getByText(/Selected Total \(1 of 2 periods\)/)).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/payment date/i), { target: { value: "2026-12-11" } });

    expect(await screen.findByText(/5 Feb 2027 to 6 Mar 2027/i)).toBeInTheDocument();
    expect(screen.getByText(/Selected Total \(0 of 2 periods\)/)).toBeInTheDocument();
    expect((screen.getByLabelText(/amount/i) as HTMLInputElement).value).toBe("0");
  });

  it("keeps a valid typed amount on refresh and prompts when it no longer fits", async () => {
    const user = userEvent.setup();
    mocks.getPaymentSummary
      .mockResolvedValueOnce(mockSummaryWithPastDuesAndCurrent)
      .mockResolvedValueOnce(mockSummaryWithPastDuesAndCurrent)
      .mockResolvedValueOnce({
        ...mockSummaryWithPastDuesAndCurrent,
        back_due: 0,
        outstanding: 1000,
        bills: [mockSummaryWithPastDuesAndCurrent.bills[3]],
      });

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    await screen.findAllByText("Rs. 4,000");
    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    await user.clear(amountInput);
    await user.type(amountInput, "1500");

    const dateInput = screen.getByLabelText(/payment date/i);
    fireEvent.change(dateInput, { target: { value: "2026-12-06" } });
    await waitFor(() => expect(mocks.getPaymentSummary).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(amountInput.value).toBe("1500"));
    expect(screen.queryByText("Check the payment amount")).not.toBeInTheDocument();

    fireEvent.change(dateInput, { target: { value: "2026-12-07" } });
    expect(await screen.findByText("Check the payment amount")).toBeInTheDocument();
    expect(amountInput.value).toBe("1500");
  });

  it("rejects an empty amount even with a discount, while allowing explicit 0", async () => {
    const user = userEvent.setup();
    mocks.getPaymentSummary.mockResolvedValue({
      ...mockSummaryWithPastDuesAndCurrent,
      back_due: 0,
      outstanding: 1000,
      bills: [mockSummaryWithPastDuesAndCurrent.bills[3]],
    });
    mocks.createPayment.mockResolvedValue({ id: "pay-waived" } as PaymentResponse);

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    const discountInput = await screen.findByRole("spinbutton", {
      name: /discount for 25 sep 2026 to 24 oct 2026/i,
    });
    await user.type(discountInput, "1000");

    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    expect(amountInput.value).toBe("0");

    await user.clear(amountInput);
    await user.click(screen.getByRole("button", { name: /^record payment$/i }));
    expect(mocks.createPayment).not.toHaveBeenCalled();

    await user.type(amountInput, "0");
    await user.click(screen.getByRole("button", { name: /^record payment$/i }));
    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        amount: 0,
        bill_ids: ["bill-current"],
        discounts: [{ monthly_bill_id: "bill-current", amount: 1000 }],
      }),
    );
  });

  it("rejects fractional amounts and hides custom coverage without an active membership", async () => {
    const user = userEvent.setup();
    mocks.getPaymentSummary.mockResolvedValue({
      ...mockSummaryWithPastDuesAndCurrent,
      back_due: 0,
      outstanding: 1000,
      bills: [
        {
          ...mockSummaryWithPastDuesAndCurrent.bills[3],
          id: "period:2026-12-05:2027-01-03",
          membership_id: "",
        },
      ],
    });

    mocks.createPayment.mockResolvedValue({ id: "pay-whole" } as PaymentResponse);

    render(
      <ToastProvider>
        <RecordPaymentModal
          isOpen={true}
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    expect(await screen.findByText(/25 Sep 2026 to 24 Oct 2026/i)).toBeInTheDocument();
    expect(screen.queryByText("Need custom dates / partial days?")).not.toBeInTheDocument();

    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    fireEvent.change(amountInput, { target: { value: "500.5" } });
    await user.click(screen.getByRole("button", { name: /^record payment$/i }));
    expect(mocks.createPayment).not.toHaveBeenCalled();

    fireEvent.change(amountInput, { target: { value: "500" } });
    await user.click(screen.getByRole("button", { name: /^record payment$/i }));
    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        amount: 500,
        bill_ids: ["period:2026-12-05:2027-01-03"],
      }),
    );
  });
});
