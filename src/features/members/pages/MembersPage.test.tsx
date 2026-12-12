import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ToastProvider } from "../../../components/feedback/ToastProvider";
import { MembersPage } from "./MembersPage";
import type { MemberResponse } from "../../../lib/api/members";

const mocks = vi.hoisted(() => ({
  listMembers: vi.fn(),
  listActivePlans: vi.fn(),
  getMemberFormSettings: vi.fn(),
}));

vi.mock("../../../lib/api/members", () => ({
  listMembers: mocks.listMembers,
  listMemberAddresses: vi.fn().mockResolvedValue([]),
  createMember: vi.fn(),
  updateMember: vi.fn(),
  archiveMember: vi.fn(),
  unarchiveMember: vi.fn(),
  permanentlyDeleteMember: vi.fn(),
}));

vi.mock("../../../lib/api/membership-plans", () => ({
  listActivePlans: mocks.listActivePlans,
}));

vi.mock("../../../lib/api/settings", () => ({
  getMemberFormSettings: mocks.getMemberFormSettings,
}));

vi.mock("../components/MemberDetailRow", () => ({
  MemberDetailRow: () => null,
}));

function member(overrides: Partial<MemberResponse> = {}): MemberResponse {
  return {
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
    monthly_fee: 2000,
    outstanding_balance: 0,
    days_since_last_payment: null,
    days_left: null,
    is_paid: true,
    created_at: "2026-06-25T10:00:00Z",
    updated_at: "2026-06-25T10:00:00Z",
    ...overrides,
  };
}

function balanceCell(name: string): HTMLElement {
  const row = screen.getByText(name).closest("tr") as HTMLElement;
  const cells = within(row).getAllByRole("cell");
  return cells[cells.length - 2];
}

function statCard(label: string): HTMLElement {
  return screen.getByText(label).parentElement as HTMLElement;
}

function renderPage(members: MemberResponse[]) {
  mocks.listMembers.mockResolvedValue(members);
  return render(
    <ToastProvider>
      <MembersPage />
    </ToastProvider>,
  );
}

describe("MembersPage balance", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.listActivePlans.mockResolvedValue([]);
    mocks.getMemberFormSettings.mockResolvedValue({ visible_fields: [] });
  });

  afterEach(cleanup);

  it("shows the negative balance of a member who prepaid upcoming periods", async () => {
    renderPage([member({ outstanding_balance: -4000, is_paid: true })]);
    expect(await screen.findByText("Ahmad Khan")).toBeInTheDocument();
    expect(within(balanceCell("Ahmad Khan")).getByText("Rs. -4,000")).toBeInTheDocument();
    expect(within(balanceCell("Ahmad Khan")).queryByText("Rs. 0")).not.toBeInTheDocument();
  });

  it("keeps showing dues for members who owe money", async () => {
    renderPage([member({ outstanding_balance: 2500, is_paid: false })]);
    expect(await screen.findByText("Ahmad Khan")).toBeInTheDocument();
    expect(within(balanceCell("Ahmad Khan")).getByText("Rs. 2,500")).toBeInTheDocument();
  });

  it("counts a prepaid member as paid and keeps gym dues from being netted down", async () => {
    renderPage([
      member({ outstanding_balance: -4000, is_paid: true }),
      member({ id: "member-2", member_number: "GYM-000002", full_name: "Bilal Khan", outstanding_balance: 1000, is_paid: false }),
    ]);
    expect(await screen.findByText("Bilal Khan")).toBeInTheDocument();

    // "Paid Status" KPI counts the prepaid member, "Unpaid / Dues" does not.
    expect(within(statCard("Paid Status")).getByText("1")).toBeInTheDocument();
    expect(within(statCard("Unpaid / Dues")).getByText("1")).toBeInTheDocument();
    // Gym-wide outstanding stays at the dues only, not 1000 - 4000.
    const outstanding = within(statCard("Outstanding"));
    expect(outstanding.getByText("Rs. 1,000")).toBeInTheDocument();
    expect(outstanding.queryByText("Rs. -3,000")).not.toBeInTheDocument();
  });

  it("shows days left for each member", async () => {
    renderPage([
      member({ days_left: 12 }),
      member({
        id: "member-2",
        member_number: "GYM-000002",
        full_name: "Bilal Khan",
        days_left: -3,
      }),
    ]);
    expect(await screen.findByText("Ahmad Khan")).toBeInTheDocument();
    expect(screen.getByText("Days Left")).toBeInTheDocument();
    expect(screen.getByText("12 days")).toBeInTheDocument();
    expect(screen.getByText("Expired 3d ago")).toBeInTheDocument();
  });

  it("marks recent admissions as New Admission and displays optional admission fee", async () => {
    const now = new Date();
    const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(
      now.getDate(),
    ).padStart(2, "0")}`;
    renderPage([
      member({
        full_name: "New Joiner",
        admission_date: today,
        admission_fee: 1500,
      }),
    ]);
    expect(await screen.findByText("New Joiner")).toBeInTheDocument();
    expect(screen.getByText("New Admission")).toBeInTheDocument();
    expect(screen.getByText("Adm: Rs. 1,500")).toBeInTheDocument();
  });

  it("sorts new admissions to the top and requires a plan when adding a member", async () => {
    const now = new Date();
    const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(
      now.getDate(),
    ).padStart(2, "0")}`;
    renderPage([
      member({
        id: "m-old",
        member_number: "GYM-000001",
        full_name: "Older Member",
        admission_date: "2025-01-01",
      }),
      member({
        id: "m-new",
        member_number: "GYM-000002",
        full_name: "Fresh Member",
        admission_date: today,
      }),
    ]);

    expect(await screen.findByText("Fresh Member")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /sort: new admission/i }));
    const rows = screen.getAllByRole("row");
    expect(within(rows[1]).getByText("Fresh Member")).toBeInTheDocument();
    expect(within(rows[2]).getByText("Older Member")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /add member/i }));
    fireEvent.change(screen.getByPlaceholderText("e.g. Ahmad Khan"), {
      target: { value: "Test Member" },
    });
    fireEvent.change(screen.getByPlaceholderText("03xxxxxxxxx"), {
      target: { value: "03001234567" },
    });
    fireEvent.click(screen.getByRole("button", { name: /register member/i }));

    expect(await screen.findByText("Membership plan is required")).toBeInTheDocument();
  });
});
