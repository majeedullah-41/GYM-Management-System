import { invokeCommand } from "../tauri";

export interface PaymentResponse {
  id: string;
  receipt_number: string;
  member_id: string;
  member_name: string | null;
  member_number: string | null;
  amount: number;
  discount_amount: number;
  payment_method: string;
  payment_date: string;
  membership_plan_id: string;
  membership_plan_name: string | null;
  membership_start_date: string;
  membership_expiry_date: string;
  payment_month?: string | null;
  description: string | null;
  reference: string | null;
  notes: string | null;
  is_voided: boolean;
  voided_at: string | null;
  void_reason: string | null;
  created_at: string;
  updated_at: string;
  allocations: PaymentAllocation[];
}

export interface MonthlyBill {
  id: string;
  membership_id: string;
  membership_plan_id: string;
  billing_period: string;
  period_start: string;
  period_end: string;
  due_date: string;
  expected_amount: number;
  paid_amount: number;
  discount_amount: number;
  remaining_amount: number;
  status: "CURRENT" | "DUE" | "PARTIALLY_PAID" | "PAID";
  coverage_kind: "cycle" | "custom";
}

export interface PaymentAllocation {
  billing_period: string;
  period_start: string;
  period_end: string;
  amount: number;
}

export interface PaymentSummary {
  plan_price: number;
  billing_cycle_days?: number;
  back_due: number;
  new_period_due: number;
  previously_paid: number;
  outstanding: number;
  is_first_payment: boolean;
  membership_start_date: string | null;
  membership_expiry_date: string | null;
  previous_dues: number;
  current_month_fee: number;
  paid_through: string | null;
  coverage_end: string | null;
  last_payment_date: string | null;
  days_since_last_payment: number | null;
  days_left: number | null;
  billing_timing: "prepaid" | "postpaid";
  bills: MonthlyBill[];
}

export interface PaymentDiscountRequest {
  monthly_bill_id: string;
  amount: number;
}

export interface CreatePaymentRequest {
  member_id: string;
  membership_plan_id: string;
  amount: number;
  payment_method: string;
  payment_date: string;
  payment_month?: string | null;
  description?: string | null;
  reference?: string | null;
  notes?: string | null;
  idempotency_key?: string | null;
  discounts?: PaymentDiscountRequest[] | null;
  bill_ids?: string[] | null;
}

export interface UpdatePaymentRequest {
  description: string | null;
  reference: string | null;
  notes: string | null;
}

export interface AdvancePeriod {
  billing_period: string;
  period_start: string;
  period_end: string;
}

export interface AdvancePaymentPreview {
  member_id: string;
  member_name: string;
  member_number: string;
  membership_plan_id: string;
  plan_name: string;
  fee: number;
  period_count: number;
  paid_through: string | null;
  coverage_start: string;
  coverage_end: string;
  coverage_periods: AdvancePeriod[];
  outstanding_dues: number;
  future_total: number;
  total: number;
}

export interface CreateAdvancePaymentRequest {
  member_id: string;
  period_count: number;
  payment_method: string;
  payment_date?: string | null;
  payment_month?: string | null;
  note?: string | null;
  idempotency_key?: string | null;
}

export interface CustomCoveragePreview {
  member_id: string;
  membership_plan_id: string;
  plan_name: string;
  agreed_fee: number;
  billing_cycle_days: number;
  from_date: string;
  to_date: string;
  days: number;
  amount: number;
  next_start_date: string;
  overlaps: boolean;
  error: string | null;
}

export interface CreateCustomPaymentRequest {
  member_id: string;
  membership_plan_id: string;
  from_date: string;
  to_date: string;
  payment_method: string;
  payment_date?: string | null;
  payment_month?: string | null;
  notes?: string | null;
  expected_amount?: number | null;
  idempotency_key?: string | null;
}

export const PAYMENT_METHODS = ["Cash", "Bank Transfer", "Card", "Other"] as const;

export async function createPayment(request: CreatePaymentRequest): Promise<PaymentResponse> {
  return invokeCommand<PaymentResponse>("create_payment", { request });
}

export async function getPayment(id: string): Promise<PaymentResponse> {
  return invokeCommand<PaymentResponse>("get_payment", { id });
}

export async function listPayments(args: {
  search?: string;
  date_from?: string;
  date_to?: string;
  member_id?: string;
  plan_id?: string;
  status?: string;
}): Promise<PaymentResponse[]> {
  return invokeCommand<PaymentResponse[]>("list_payments", {
    search: args.search ?? null,
    dateFrom: args.date_from ?? null,
    dateTo: args.date_to ?? null,
    memberId: args.member_id ?? null,
    planId: args.plan_id ?? null,
    status: args.status ?? null,
  });
}

export async function updatePayment(
  id: string,
  request: UpdatePaymentRequest,
): Promise<PaymentResponse> {
  return invokeCommand<PaymentResponse>("update_payment", { id, request });
}

export async function listMemberPayments(memberId: string): Promise<PaymentResponse[]> {
  return invokeCommand<PaymentResponse[]>("list_member_payments", {
    memberId: memberId,
  });
}

export async function getPaymentSummary(
  memberId: string,
  planId: string,
  paymentDate?: string | null,
): Promise<PaymentSummary> {
  return invokeCommand<PaymentSummary>("get_payment_summary", {
    memberId: memberId,
    planId: planId,
    paymentDate: paymentDate ?? null,
  });
}

export async function previewAdvancePayment(
  memberId: string,
  periodCount: number,
): Promise<AdvancePaymentPreview> {
  return invokeCommand<AdvancePaymentPreview>("preview_advance_payment", {
    memberId: memberId,
    periodCount: periodCount,
  });
}

export async function createAdvancePayment(
  request: CreateAdvancePaymentRequest,
): Promise<PaymentResponse> {
  return invokeCommand<PaymentResponse>("create_advance_payment", { request });
}

export async function previewCustomPayment(
  memberId: string,
  fromDate: string,
  toDate: string,
): Promise<CustomCoveragePreview> {
  return invokeCommand<CustomCoveragePreview>("preview_custom_payment", {
    memberId,
    fromDate,
    toDate,
  });
}

export async function createCustomPayment(
  request: CreateCustomPaymentRequest,
): Promise<PaymentResponse> {
  return invokeCommand<PaymentResponse>("create_custom_payment", { request });
}

export async function voidPayment(id: string, reason: string): Promise<PaymentResponse> {
  return invokeCommand<PaymentResponse>("void_payment", {
    id,
    request: { reason },
  });
}
