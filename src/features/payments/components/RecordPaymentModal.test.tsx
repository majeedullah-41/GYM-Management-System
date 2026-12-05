import { cleanup, render, screen } from "@testing-library/react";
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
  membership_plan_id: "plan-1",
  membership_plan_name: "Monthly Plan",
  membership_start_date: "2026-06-25",
  membership_expiry_date: null,
  membership_status: "active",
  monthly_fee: 1000,
  outstanding_balance: 4000,
  days_since_last_payment: null,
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

const today = new Date().toISOString().split("T")[0];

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
      period_start: today,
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
  });

  it("defaults to selecting all ended postpaid periods when past dues exist", async () => {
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

    // Outstanding due shows Rs. 4,000
    expect(
      (await screen.findAllByText("Rs. 4,000", {}, { timeout: 5000 })).length,
    ).toBeGreaterThan(0);

    // All ended periods are due under postpaid billing.
    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    expect(amountInput.value).toBe("4000");
    expect(screen.getByText(/Selected Total \(4 of 4 periods\)/)).toBeInTheDocument();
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
          onClose={() => {}}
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
    const user = userEvent.setup();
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

    // All ended periods start selected; clear them, then select all again.
    await user.click(screen.getByTitle(/deselect all/i));
    await user.click(screen.getByTitle(/select all/i));

    // Amount input should now update to 4000
    const amountInput = screen.getByLabelText(/amount/i) as HTMLInputElement;
    expect(amountInput.value).toBe("4000");

    // Submit payment
    mocks.createPayment.mockResolvedValue({ id: "pay-all" });
    const recordBtn = screen.getByRole("button", { name: /^record payment$/i });
    await user.click(recordBtn);

    // Verify createPayment received all 4 bill IDs
    expect(mocks.createPayment).toHaveBeenCalledWith(
      expect.objectContaining({
        amount: 4000,
        bill_ids: ["bill-past-1", "bill-past-2", "bill-past-3", "bill-current"],
      }),
    );
  });

  it("only pays marked periods when individual checkboxes are toggled", async () => {
    const user = userEvent.setup();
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
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    await screen.findAllByText("Rs. 4,000");

    expect(screen.getByText("Pay for a custom coverage window")).toBeInTheDocument();
    expect(mocks.previewCustomPayment).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: /^record payment$/i })).toBeEnabled();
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
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    await screen.findByText("Pay for a custom coverage window");
    await user.click(screen.getByLabelText(/pay for a custom coverage window/i));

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
          onClose={() => {}}
          initialMemberId="member-1"
          onPaymentRecorded={() => {}}
        />
      </ToastProvider>,
    );

    await screen.findByText("Pay for a custom coverage window");
    await user.click(screen.getByLabelText(/pay for a custom coverage window/i));

    expect(
      await screen.findByText(
        "This window overlaps an existing bill. Next free start is 2026-11-23.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Pay Rs\. 1,000/ })).toBeDisabled();
    expect(mocks.createCustomPayment).not.toHaveBeenCalled();
    expect(mocks.createPayment).not.toHaveBeenCalled();
  });
});
