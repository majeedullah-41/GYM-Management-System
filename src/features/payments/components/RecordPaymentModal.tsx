import { useEffect, useMemo, useRef, useState } from "react";
import { Calendar, ChevronDown, ChevronRight, Info, Plus, Search } from "lucide-react";
import { Modal } from "../../../components/ui/Modal";
import { Button } from "../../../components/ui/Button";
import { Select } from "../../../components/ui/Select";
import { useToast } from "../../../components/feedback/ToastProvider";
import {
  createCustomPayment,
  createPayment,
  getPaymentSummary,
  listMemberPayments,
  previewCustomPayment,
  type CustomCoveragePreview,
  type PaymentResponse,
  type PaymentSummary,
} from "../../../lib/api/payments";
import { listMembers, type MemberResponse } from "../../../lib/api/members";
import { listActivePlans, type PlanResponse } from "../../../lib/api/membership-plans";
import { getPaymentFormSettings } from "../../../lib/api/settings";
import { formatCurrency, formatDate, formatPeriod } from "../../../lib/utils/format";
import { ReceiptPreview } from "../../receipts/components/ReceiptPreview";
import { PaymentFormFields } from "./PaymentFormFields";
import {
  DEFAULT_VISIBLE_PAYMENT_FIELDS,
  normalizePaymentFields,
  type PaymentFieldKey,
} from "../paymentFields";

interface Props {
  isOpen: boolean;
  onClose: () => void;
  initialMemberId?: string | null;
  onPaymentRecorded: () => void;
}

function memberInitials(name: string) {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase())
    .join("");
}

interface PeriodRow {
  id: string;
  period_start: string;
  period_end: string;
  remaining_amount: number;
  displayStatus: "DUE" | "PARTIALLY_PAID" | "CURRENT" | "UPCOMING";
  isCurrent: boolean;
  isDueByDefault: boolean;
}

function planCadence(plan: PlanResponse) {
  if (plan.duration_days === 1) return "per day";
  if (plan.duration_days === 7) return "per week";
  if (plan.duration_days >= 28 && plan.duration_days <= 31) return "per month";
  return `per ${plan.duration_days} days`;
}

function todayIso() {
  const now = new Date();
  const year = now.getFullYear();
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

function buildTablePeriods(
  summary: PaymentSummary,
  todayStr: string,
  fallbackDurationDays: number | undefined,
  upcomingCount: number,
): PeriodRow[] {
  const postpaid = summary.billing_timing === "postpaid";
  const unpaidRows: PeriodRow[] = summary.bills
    .filter((bill) => bill.remaining_amount > 0)
    .slice()
    .sort((a, b) => a.period_start.localeCompare(b.period_start))
    .map((bill) => {
      const isFuture = bill.period_start > todayStr;
      const isEnded = bill.period_end <= todayStr;
      const isInWindow = !isFuture && bill.period_start <= todayStr && bill.period_end >= todayStr;
      const isCurrent =
        !isFuture &&
        (bill.status === "CURRENT" || isInWindow) &&
        !(postpaid && isEnded);

      let displayStatus: PeriodRow["displayStatus"] = "DUE";
      if (isFuture) {
        displayStatus = "UPCOMING";
      } else if (bill.status === "PARTIALLY_PAID") {
        displayStatus = "PARTIALLY_PAID";
      } else if (isCurrent) {
        displayStatus = "CURRENT";
      }

      return {
        id: bill.id,
        period_start: bill.period_start,
        period_end: bill.period_end,
        remaining_amount: bill.remaining_amount,
        displayStatus,
        isCurrent,
        isDueByDefault: postpaid ? isEnded : !isFuture,
      };
    });

  const latestEnd =
    summary.bills.length > 0
      ? summary.bills.reduce(
        (max, bill) => (bill.period_end > max ? bill.period_end : max),
        summary.bills[0].period_end,
      )
      : null;
  const cycleDays = summary.billing_cycle_days ?? fallbackDurationDays ?? 30;
  let cursor = latestEnd ? addDays(latestEnd, 1) : (summary.membership_start_date ?? todayStr);

  const upcomingRows: PeriodRow[] = [];
  for (let i = 0; i < upcomingCount; i += 1) {
    const start = cursor;
    const end = addDays(start, cycleDays - 1);
    upcomingRows.push({
      id: `upcoming:${start}:${end}`,
      period_start: start,
      period_end: end,
      remaining_amount: summary.plan_price,
      displayStatus: "UPCOMING",
      isCurrent: false,
      isDueByDefault: false,
    });
    cursor = addDays(end, 1);
  }

  return [...unpaidRows, ...upcomingRows];
}

function addDays(date: string, days: number) {
  const [year, month, day] = date.split("-").map(Number);
  const value = new Date(Date.UTC(year, month - 1, day));
  value.setUTCDate(value.getUTCDate() + days);
  return value.toISOString().split("T")[0];
}

function sumPayableForPeriods(
  periods: PeriodRow[],
  discountsById: Record<string, string>,
): number {
  return periods.reduce((sum, period) => {
    const raw = discountsById[period.id];
    const disc = raw ? Math.floor(Number(raw)) || 0 : 0;
    return sum + Math.max(0, period.remaining_amount - disc);
  }, 0);
}

function validatePaymentAmount(
  rawAmount: string,
  payable: number,
  hasSelectedDiscount: boolean,
): { ok: true; value: number } | { ok: false; message: string } {
  const trimmed = rawAmount.trim();
  if (trimmed === "") {
    return { ok: false, message: "Enter a valid amount" };
  }
  const value = Number(trimmed);
  if (!Number.isInteger(value) || value < 0) {
    return { ok: false, message: "Enter a valid amount" };
  }
  if (value > payable) {
    return {
      ok: false,
      message: `Amount cannot exceed selected net payable (${formatCurrency(payable)})`,
    };
  }
  if (value === 0 && !hasSelectedDiscount) {
    return { ok: false, message: "Enter a valid amount" };
  }
  return { ok: true, value };
}

export function RecordPaymentModal({ isOpen, onClose, initialMemberId, onPaymentRecorded }: Props) {
  const { addToast } = useToast();
  const [members, setMembers] = useState<MemberResponse[]>([]);
  const [memberSearch, setMemberSearch] = useState("");
  const [memberDropdownOpen, setMemberDropdownOpen] = useState(false);
  const [selectedMember, setSelectedMember] = useState<MemberResponse | null>(null);
  const memberDropdownRef = useRef<HTMLDivElement>(null);
  const requestKeyRef = useRef(crypto.randomUUID());
  const customRequestKeyRef = useRef(crypto.randomUUID());
  const pendingSubmissionRef = useRef<Parameters<typeof createPayment>[0] | null>(null);
  const sessionKeyRef = useRef(0);
  const summaryKeyRef = useRef<string | null>(null);
  const summaryNeedsDefaultsRef = useRef(true);

  const [plans, setPlans] = useState<PlanResponse[]>([]);
  const [selectedPlanId, setSelectedPlanId] = useState("");
  const [amount, setAmountState] = useState("");
  // Latest amount for async summary callbacks; kept in sync by the setters below.
  const amountRef = useRef("");
  // True when the operator typed the amount; false when it was calculated from the selection.
  const amountEditedRef = useRef(false);
  const setAmount = (value: string) => {
    amountEditedRef.current = false;
    amountRef.current = value;
    setAmountState(value);
  };
  const handleAmountInput = (value: string) => {
    amountEditedRef.current = true;
    amountRef.current = value;
    pendingSubmissionRef.current = null;
    setAmountState(value);
  };
  const addToastRef = useRef(addToast);
  useEffect(() => {
    addToastRef.current = addToast;
  }, [addToast]);
  const [method, setMethod] = useState("Cash");
  const [paymentDate, setPaymentDate] = useState(todayIso);
  const [paymentMonth, setPaymentMonth] = useState("");
  const [notes, setNotes] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [completedPaymentId, setCompletedPaymentId] = useState<string | null>(null);
  const [todayStr, setTodayStr] = useState(todayIso);
  const [summary, setSummary] = useState<PaymentSummary | null>(null);
  const [summaryLoading, setSummaryLoading] = useState(false);
  const [summaryError, setSummaryError] = useState<string | null>(null);
  const [summaryRefreshNonce, setSummaryRefreshNonce] = useState(0);
  // member|plan|payment date of the last summary the server returned successfully.
  const [acceptedSummaryKey, setAcceptedSummaryKey] = useState<string | null>(null);
  const [currentPlanLoading, setCurrentPlanLoading] = useState(false);
  const [lastPayment, setLastPayment] = useState<PaymentResponse | null>(null);
  const [detailsOpen, setDetailsOpen] = useState(false);
  const [discounts, setDiscounts] = useState<Record<string, string>>({});
  const [selectedBillIds, setSelectedBillIds] = useState<Set<string>>(new Set());
  const [upcomingCount, setUpcomingCount] = useState(1);
  const prevPeriodsRef = useRef<PeriodRow[]>([]);
  const selectedBillIdsRef = useRef(selectedBillIds);
  const discountsRef = useRef(discounts);
  const upcomingCountRef = useRef(upcomingCount);
  const customEnabledRef = useRef(false);
  const [formFieldKeys, setFormFieldKeys] = useState<PaymentFieldKey[]>(
    DEFAULT_VISIBLE_PAYMENT_FIELDS,
  );
  const [customEnabled, setCustomEnabled] = useState(false);
  const [customFrom, setCustomFrom] = useState("");
  const [customTo, setCustomTo] = useState("");
  const [customPreview, setCustomPreview] = useState<CustomCoveragePreview | null>(null);
  const [customPreviewKey, setCustomPreviewKey] = useState<string | null>(null);
  const [customLoading, setCustomLoading] = useState(false);
  const [customError, setCustomError] = useState<string | null>(null);
  const [completedCustom, setCompletedCustom] = useState<CustomCoveragePreview | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    getPaymentFormSettings()
      .then((settings) => {
        if (!cancelled) setFormFieldKeys(normalizePaymentFields(settings.visible_fields));
      })
      .catch(() => {
        if (!cancelled) setFormFieldKeys(DEFAULT_VISIBLE_PAYMENT_FIELDS);
      });
    return () => {
      cancelled = true;
    };
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const refreshDate = () => setTodayStr(todayIso());
    refreshDate();
    const interval = window.setInterval(refreshDate, 60_000);
    return () => window.clearInterval(interval);
  }, [isOpen]);

  const visibleFields = useMemo(() => new Set<PaymentFieldKey>(formFieldKeys), [formFieldKeys]);

  useEffect(() => {
    if (!isOpen) return;
    listMembers({ include_archived: false })
      .then(setMembers)
      .catch(() => { });
    listActivePlans()
      .then(setPlans)
      .catch(() => { });
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    setSelectedMember(null);
    setMemberSearch("");
    setSelectedPlanId("");
    setAmount("");
    setMethod("Cash");
    setPaymentDate(todayIso());
    setTodayStr(todayIso());
    setPaymentMonth("");
    setNotes("");
    setCompletedPaymentId(null);
    setSummary(null);
    setAcceptedSummaryKey(null);
    setSummaryError(null);
    setDetailsOpen(false);
    setDiscounts({});
    setSelectedBillIds(new Set());
    setUpcomingCount(1);
    setMemberDropdownOpen(false);
    setCustomEnabled(false);
    setCustomFrom("");
    setCustomTo("");
    setCustomPreview(null);
    setCustomPreviewKey(null);
    setCustomError(null);
    setCompletedCustom(null);
    requestKeyRef.current = crypto.randomUUID();
    customRequestKeyRef.current = crypto.randomUUID();
    pendingSubmissionRef.current = null;
    sessionKeyRef.current += 1;
  }, [isOpen, initialMemberId]);

  // Only rotate the regular draft key when the member or plan changes, never when
  // toggling between regular and custom coverage so an unchanged draft keeps its key.
  useEffect(() => {
    requestKeyRef.current = crypto.randomUUID();
    pendingSubmissionRef.current = null;
  }, [isOpen, selectedMember?.id, selectedPlanId]);

  useEffect(() => {
    sessionKeyRef.current += 1;
    customRequestKeyRef.current = crypto.randomUUID();
  }, [isOpen, selectedMember?.id, selectedPlanId, customFrom, customTo]);

  useEffect(() => {
    if (!isOpen || !initialMemberId) return;
    const member = members.find((item) => item.id === initialMemberId);
    if (member) {
      setSelectedMember(member);
      setMemberSearch(member.full_name);
    }
  }, [isOpen, initialMemberId, members]);

  useEffect(() => {
    if (!selectedMember || !isOpen) {
      setLastPayment(null);
      return;
    }

    let cancelled = false;
    setCurrentPlanLoading(true);
    setLastPayment(null);
    listMemberPayments(selectedMember.id)
      .then((payments) => {
        if (cancelled) return;
        const latest = payments
          .filter((payment) => !payment.is_voided)
          .sort((a, b) =>
            (b.payment_date + b.created_at).localeCompare(a.payment_date + a.created_at),
          )[0];
        setLastPayment(latest ?? null);

        const planId = selectedMember.membership_plan_id ?? latest?.membership_plan_id ?? "";
        setSelectedPlanId(plans.some((plan) => plan.id === planId) ? planId : "");
      })
      .catch(() => setSelectedPlanId(""))
      .finally(() => {
        if (!cancelled) setCurrentPlanLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [selectedMember, isOpen, plans]);

  useEffect(() => {
    if (!isOpen) return;
    const closeDropdown = (event: MouseEvent) => {
      if (memberDropdownRef.current && !memberDropdownRef.current.contains(event.target as Node)) {
        setMemberDropdownOpen(false);
      }
    };
    document.addEventListener("mousedown", closeDropdown);
    return () => document.removeEventListener("mousedown", closeDropdown);
  }, [isOpen]);

  const selectedPlan = plans.find((plan) => plan.id === selectedPlanId);
  const selectedPlanDurationRef = useRef<number | undefined>(selectedPlan?.duration_days);
  useEffect(() => {
    selectedBillIdsRef.current = selectedBillIds;
    discountsRef.current = discounts;
    upcomingCountRef.current = upcomingCount;
    selectedPlanDurationRef.current = selectedPlan?.duration_days;
    customEnabledRef.current = customEnabled;
  }, [selectedBillIds, discounts, upcomingCount, selectedPlan?.duration_days, customEnabled]);

  useEffect(() => {
    if (!selectedMember || !selectedPlanId || !isOpen) {
      summaryKeyRef.current = null;
      summaryNeedsDefaultsRef.current = true;
      prevPeriodsRef.current = [];
      setSummary(null);
      setAcceptedSummaryKey(null);
      setSummaryError(null);
      setSummaryLoading(false);
      return;
    }

    const summaryKey = `${selectedMember.id}|${selectedPlanId}`;
    if (summaryKeyRef.current !== summaryKey) {
      summaryKeyRef.current = summaryKey;
      summaryNeedsDefaultsRef.current = true;
      prevPeriodsRef.current = [];
      setSummary(null);
      setSummaryError(null);
    }
    const resetDefaults = summaryNeedsDefaultsRef.current;
    let cancelled = false;
    setSummaryLoading(true);
    setSummaryError(null);
    setAcceptedSummaryKey(null);
    if (resetDefaults) {
      setDetailsOpen(false);
      setDiscounts({});
      setUpcomingCount(1);
      setCustomEnabled(false);
      setCustomPreview(null);
      setCustomPreviewKey(null);
      setCustomError(null);
    }

    const validPaymentDate = /^\d{4}-\d{2}-\d{2}$/.test(paymentDate) ? paymentDate : null;
    const requestContextKey = `${selectedMember.id}|${selectedPlanId}|${validPaymentDate ?? ""}|${todayStr}|${summaryRefreshNonce}`;
    getPaymentSummary(selectedMember.id, selectedPlanId, validPaymentDate)
      .then((result) => {
        if (cancelled) return;
        setSummary(result);
        setAcceptedSummaryKey(requestContextKey);
        setSummaryError(null);
        if (resetDefaults) {
          const unpaid = result.bills.filter((b) => b.remaining_amount > 0);
          const collectible =
            result.billing_timing === "postpaid"
              ? unpaid.filter((b) => b.period_end <= todayStr)
              : unpaid.filter((b) => b.period_start <= todayStr);
          const current = collectible.find(
            (b) =>
              b.status === "CURRENT" ||
              (b.period_start <= todayStr && b.period_end >= todayStr),
          );

          let initialSelection: Set<string>;
          if (result.billing_timing === "postpaid") {
            initialSelection = new Set(collectible.map((b) => b.id));
            setAmount(
              String(collectible.reduce((sum, bill) => sum + bill.remaining_amount, 0)),
            );
          } else if (current) {
            initialSelection = new Set([current.id]);
            setAmount(String(current.remaining_amount));
          } else {
            initialSelection = new Set(collectible.map((b) => b.id));
            setAmount(String(result.outstanding));
          }
          setSelectedBillIds(initialSelection);
          setDetailsOpen(true);
          summaryNeedsDefaultsRef.current = false;
          return;
        }

        // Reconcile existing selections & discounts across rollovers (upcoming token -> persisted bill ID)
        // or preview shifts (when paymentDate changes for a member without an open membership).
        const nextPeriods = buildTablePeriods(
          result,
          todayStr,
          selectedPlanDurationRef.current,
          upcomingCountRef.current,
        );
        const prevPeriods = prevPeriodsRef.current;
        const prevById = new Map(prevPeriods.map((p) => [p.id, p]));
        const nextIds = new Set(nextPeriods.map((p) => p.id));
        const nextByRange = new Map(
          nextPeriods.map((p) => [`${p.period_start}|${p.period_end}`, p]),
        );
        const prevNonUpcoming = prevPeriods.filter((p) => !p.id.startsWith("upcoming:"));
        const nextNonUpcoming = nextPeriods.filter((p) => !p.id.startsWith("upcoming:"));
        // Ranges that now exist as fully settled bills must not carry selection/discount
        // over to a different (newly generated) period.
        const settledRanges = new Set(
          result.bills
            .filter((b) => b.remaining_amount <= 0)
            .map((b) => `${b.period_start}|${b.period_end}`),
        );

        const mapOldId = (oldId: string): PeriodRow | undefined => {
          if (nextIds.has(oldId)) {
            return nextPeriods.find((p) => p.id === oldId);
          }
          const prev = prevById.get(oldId);
          if (!prev) return undefined;
          const prevRange = `${prev.period_start}|${prev.period_end}`;
          const exactRangeMatch = nextByRange.get(prevRange);
          if (exactRangeMatch) return exactRangeMatch;
          if (settledRanges.has(prevRange)) return undefined;
          if (oldId.startsWith("period:") || oldId.startsWith("preview:")) {
            const idx = prevNonUpcoming.findIndex((p) => p.id === oldId);
            const candidate = idx >= 0 ? nextNonUpcoming[idx] : undefined;
            return candidate &&
              (candidate.id.startsWith("period:") || candidate.id.startsWith("preview:"))
              ? candidate
              : undefined;
          }
          // Upcoming tokens only carry over via exact-range match; if the range
          // disappeared, clear selection and discount so the operator re-selects.
          return undefined;
        };

        const reconciledIds = new Set<string>();
        for (const oldId of selectedBillIdsRef.current) {
          const target = mapOldId(oldId);
          if (target) reconciledIds.add(target.id);
        }

        const reconciledDiscounts: Record<string, string> = {};
        for (const [oldId, rawDisc] of Object.entries(discountsRef.current)) {
          const target = mapOldId(oldId);
          if (!target) continue;
          const numeric = Math.floor(Number(rawDisc)) || 0;
          const clamped = Math.min(numeric, Math.max(0, target.remaining_amount));
          if (clamped > 0) {
            reconciledDiscounts[target.id] = String(clamped);
          }
        }

        setSelectedBillIds(reconciledIds);
        setDiscounts(reconciledDiscounts);
        const selectedNext = nextPeriods.filter((p) => reconciledIds.has(p.id));
        const payable = sumPayableForPeriods(selectedNext, reconciledDiscounts);
        if (!amountEditedRef.current) {
          setAmount(String(payable));
        } else if (!customEnabledRef.current) {
          const hasSelectedDiscount = selectedNext.some((p) => {
            const raw = reconciledDiscounts[p.id];
            return raw ? (Math.floor(Number(raw)) || 0) > 0 : false;
          });
          const validation = validatePaymentAmount(
            amountRef.current,
            payable,
            hasSelectedDiscount,
          );
          if (reconciledIds.size === 0 || !validation.ok) {
            addToastRef.current({
              variant: "warning",
              title: "Check the payment amount",
              message: `The refreshed selection totals ${formatCurrency(payable)}. Correct the entered amount before recording.`,
            });
          }
        }
      })
      .catch((err) => {
        if (cancelled) return;
        if (resetDefaults) {
          setSummary(null);
        }
        setSummaryError(
          err instanceof Error ? err.message : "Could not load payment details",
        );
      })
      .finally(() => {
        if (!cancelled) setSummaryLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedMember, selectedPlanId, isOpen, todayStr, paymentDate, summaryRefreshNonce]);

  const currentSummaryContextKey =
    selectedMember && selectedPlanId
      ? `${selectedMember.id}|${selectedPlanId}|${/^\d{4}-\d{2}-\d{2}$/.test(paymentDate) ? paymentDate : ""}|${todayStr}|${summaryRefreshNonce}`
      : null;
  const summaryContextAccepted =
    !!currentSummaryContextKey && acceptedSummaryKey === currentSummaryContextKey;

  const customRequestKey =
    selectedMember && selectedPlanId && customFrom && customTo
      ? `${selectedMember.id}|${selectedPlanId}|${customFrom}|${customTo}`
      : null;
  const customQuoteValid =
    !!customPreview &&
    !!customRequestKey &&
    customPreviewKey === customRequestKey &&
    customPreview.member_id === selectedMember?.id &&
    customPreview.membership_plan_id === selectedPlanId &&
    customPreview.from_date === customFrom &&
    customPreview.to_date === customTo;
  const customPending = customEnabled && customLoading;
  const customBlocked =
    customEnabled && (!customQuoteValid || customPreview?.overlaps || !!customError);

  useEffect(() => {
    if (
      !isOpen ||
      !selectedMember ||
      !selectedPlanId ||
      !customEnabled ||
      !customFrom ||
      !customTo
    ) {
      setCustomPreview(null);
      setCustomPreviewKey(null);
      setCustomError(null);
      setCustomLoading(false);
      return;
    }
    let cancelled = false;
    const requestKey = `${selectedMember.id}|${selectedPlanId}|${customFrom}|${customTo}`;
    setCustomLoading(true);
    setCustomError(null);
    const timer = setTimeout(() => {
      previewCustomPayment(selectedMember.id, customFrom, customTo)
        .then((result) => {
          if (cancelled) return;
          setCustomPreview(result);
          setCustomPreviewKey(requestKey);
          setCustomError(result.overlaps ? result.error : null);
        })
        .catch((err) => {
          if (cancelled) return;
          setCustomPreview(null);
          setCustomPreviewKey(null);
          setCustomError(
            err instanceof Error ? err.message : "Could not calculate this coverage window",
          );
        })
        .finally(() => {
          if (!cancelled) setCustomLoading(false);
        });
    }, 250);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [
    isOpen,
    selectedMember,
    selectedPlanId,
    customEnabled,
    customFrom,
    customTo,
  ]);

  const toggleCustom = (enabled: boolean) => {
    setCustomEnabled(enabled);
    if (!enabled) {
      setCustomPreview(null);
      setCustomPreviewKey(null);
      setCustomError(null);
      setCustomLoading(false);
      return;
    }
    // Start from the earliest untouched unpaid period so the operator can adjust its
    // dates cleanly (e.g. aligning the next cycle to the 1st of the month).
    const firstUnpaid = summary?.bills
      .filter((b) => b.paid_amount === 0 && b.discount_amount === 0 && b.remaining_amount > 0)
      .slice()
      .sort((a, b) => a.period_start.localeCompare(b.period_start))[0];
    if (firstUnpaid) {
      setCustomFrom(firstUnpaid.period_start);
      setCustomTo(firstUnpaid.period_end);
      return;
    }
    const touchedEnds = (summary?.bills ?? [])
      .filter((b) => b.paid_amount > 0 || b.discount_amount > 0 || b.remaining_amount === 0)
      .map((b) => b.period_end)
      .sort();
    const latestTouchedEnd = touchedEnds[touchedEnds.length - 1];
    const nextStart =
      latestTouchedEnd != null
        ? addDays(latestTouchedEnd, 1)
        : summary?.paid_through != null
          ? addDays(summary.paid_through, 1)
          : summary?.coverage_end != null
            ? addDays(summary.coverage_end, 1)
            : (summary?.membership_start_date ?? todayStr);
    const cycleDays = summary?.billing_cycle_days ?? selectedPlan?.duration_days ?? 30;
    setCustomFrom(nextStart);
    setCustomTo(addDays(nextStart, cycleDays - 1));
  };

  const filteredMembers = useMemo(() => {
    const query = memberSearch.trim().toLowerCase();
    if (!query) return members;
    return members.filter(
      (member) =>
        member.full_name.toLowerCase().includes(query) ||
        member.member_number.toLowerCase().includes(query) ||
        (member.phone || "").toLowerCase().includes(query),
    );
  }, [members, memberSearch]);

  const tablePeriods = useMemo<PeriodRow[]>(() => {
    if (!summary) return [];
    return buildTablePeriods(summary, todayStr, selectedPlan?.duration_days, upcomingCount);
  }, [summary, todayStr, selectedPlan?.duration_days, upcomingCount]);

  useEffect(() => {
    prevPeriodsRef.current = tablePeriods;
  }, [tablePeriods]);

  const selectedPeriods = useMemo(
    () => tablePeriods.filter((period) => selectedBillIds.has(period.id)),
    [tablePeriods, selectedBillIds],
  );

  const unselectedDuePeriods = useMemo(
    () => tablePeriods.filter((period) => period.isDueByDefault && !selectedBillIds.has(period.id)),
    [tablePeriods, selectedBillIds],
  );

  const unselectedDuesTotal = useMemo(
    () => unselectedDuePeriods.reduce((sum, period) => sum + period.remaining_amount, 0),
    [unselectedDuePeriods],
  );

  const totalDiscount = useMemo(
    () =>
      selectedPeriods.reduce((sum, period) => {
        const raw = discounts[period.id];
        return sum + (raw ? Math.floor(Number(raw)) || 0 : 0);
      }, 0),
    [selectedPeriods, discounts],
  );

  const payableAfterDiscount = useMemo(
    () => sumPayableForPeriods(selectedPeriods, discounts),
    [selectedPeriods, discounts],
  );

  const computePayable = (nextIds: Set<string>, nextDiscounts: Record<string, string>) =>
    sumPayableForPeriods(
      tablePeriods.filter((period) => nextIds.has(period.id)),
      nextDiscounts,
    );

  const handleDiscountChange = (periodId: string, value: string) => {
    if (customEnabled) return;
    const period = tablePeriods.find((item) => item.id === periodId);
    if (!period) return;
    pendingSubmissionRef.current = null;
    const trimmed = value.trim();
    if (trimmed === "") {
      const next = { ...discounts };
      delete next[periodId];
      setDiscounts(next);
      setAmount(String(computePayable(selectedBillIds, next)));
      return;
    }
    const parsed = Number(trimmed);
    if (!Number.isInteger(parsed) || parsed < 0) {
      return;
    }
    const clamped = Math.min(parsed, Math.max(0, period.remaining_amount));
    const next = { ...discounts };
    if (clamped <= 0) {
      delete next[periodId];
    } else {
      next[periodId] = String(clamped);
    }
    setDiscounts(next);
    setAmount(String(computePayable(selectedBillIds, next)));
  };

  const toggleBillSelection = (periodId: string) => {
    if (customEnabled) return;
    pendingSubmissionRef.current = null;
    const next = new Set(selectedBillIds);
    if (next.has(periodId)) {
      next.delete(periodId);
    } else {
      next.add(periodId);
    }
    setSelectedBillIds(next);
    setAmount(String(computePayable(next, discounts)));
  };

  const selectAllBills = () => {
    if (customEnabled) return;
    pendingSubmissionRef.current = null;
    const next = new Set(tablePeriods.map((period) => period.id));
    setSelectedBillIds(next);
    setAmount(String(computePayable(next, discounts)));
  };

  const hasOpenMembership = Boolean(
    summary &&
      (summary.bills.length === 0 || summary.bills.some((bill) => bill.membership_id.length > 0)),
  );

  const isAllSelected =
    tablePeriods.length > 0 && selectedPeriods.length === tablePeriods.length;

  const selectMember = (member: MemberResponse) => {
    setSelectedMember(member);
    setMemberSearch(member.full_name);
    setMemberDropdownOpen(false);
    setSelectedPlanId("");
    setSummary(null);
    setSummaryError(null);
    setAmount("");
    setDiscounts({});
    setSelectedBillIds(new Set());
    setUpcomingCount(1);
    setCustomEnabled(false);
    setCustomFrom("");
    setCustomTo("");
    setCustomPreview(null);
    setCustomPreviewKey(null);
    setCustomError(null);
  };

  const handleCustomSubmit = async () => {
    if (!selectedMember || !selectedPlanId || !customQuoteValid || !customPreview) return;
    const preview = customPreview;
    const session = sessionKeyRef.current;
    try {
      setSubmitting(true);
      const payment = await createCustomPayment({
        member_id: selectedMember.id,
        membership_plan_id: selectedPlanId,
        from_date: preview.from_date,
        to_date: preview.to_date,
        payment_method: method,
        payment_date: paymentDate,
        payment_month: paymentMonth.trim() || null,
        notes: notes.trim() || null,
        expected_amount: preview.amount,
        idempotency_key: customRequestKeyRef.current,
      });
      addToast({
        variant: "success",
        title: "Coverage payment recorded",
        message: `${formatCurrency(payment.amount)} covers ${formatPeriod(
          preview.from_date,
          preview.to_date,
        )}.`,
      });
      onPaymentRecorded();
      if (session === sessionKeyRef.current) {
        setCompletedCustom(preview);
        setCompletedPaymentId(payment.id);
      }
      customRequestKeyRef.current = crypto.randomUUID();
    } catch (error) {
      addToast({
        variant: "error",
        title: "Coverage payment failed",
        message: error instanceof Error ? error.message : "Could not record coverage payment",
      });
    } finally {
      setSubmitting(false);
    }
  };

  const handleSubmit = async () => {
    if (!selectedMember) {
      addToast({ variant: "warning", title: "Select a member" });
      return;
    }
    if (!selectedPlanId) {
      addToast({ variant: "warning", title: "Select a plan" });
      return;
    }
    if (customEnabled) {
      if (customPending) {
        addToast({
          variant: "warning",
          title: customError ? "Coverage window unavailable" : "Calculating coverage",
          message: customError ?? "Please wait for the amount to load.",
        });
        return;
      }
      if (customBlocked || !customQuoteValid || !customPreview) {
        addToast({
          variant: "warning",
          title: "Coverage window unavailable",
          message: customError ?? "Adjust the dates to a free window.",
        });
        return;
      }
      await handleCustomSubmit();
      return;
    }
    // If a prior submission lost its response and the operator hasn't edited the draft,
    // replay the exact original payload under its idempotency key so the backend returns
    // the committed receipt even if a summary refresh already cleared/rolled over the row.
    const pendingRetry = pendingSubmissionRef.current;
    if (
      pendingRetry &&
      pendingRetry.member_id === selectedMember.id &&
      pendingRetry.membership_plan_id === selectedPlanId &&
      pendingRetry.idempotency_key === requestKeyRef.current
    ) {
      try {
        setSubmitting(true);
        const payment = await createPayment(pendingRetry);
        addToast({
          variant: "success",
          title: "Payment recorded",
          message: `${formatCurrency(pendingRetry.amount)} payment from ${selectedMember.full_name} saved.`,
        });
        onPaymentRecorded();
        setCompletedPaymentId(payment.id);
        pendingSubmissionRef.current = null;
        requestKeyRef.current = crypto.randomUUID();
      } catch (error) {
        addToast({
          variant: "error",
          title: "Payment failed",
          message: error instanceof Error ? error.message : "Could not record payment",
        });
      } finally {
        setSubmitting(false);
      }
      return;
    }

    if (!/^\d{4}-\d{2}-\d{2}$/.test(paymentDate.trim())) {
      addToast({ variant: "warning", title: "Select a valid payment date" });
      return;
    }
    if (selectedPeriods.length === 0) {
      addToast({ variant: "warning", title: "Please select at least one billing period to pay" });
      return;
    }
    if (!summaryContextAccepted) {
      addToast({
        variant: "warning",
        title: "Payment details are out of date",
        message: summaryLoading
          ? "Please wait for the payment details to load."
          : "Reload the payment details for the selected member, plan, and date before recording.",
      });
      return;
    }
    const discountEntries = selectedPeriods.flatMap((period) => {
      const raw = discounts[period.id];
      const discountAmount = raw ? Math.floor(Number(raw)) || 0 : 0;
      return discountAmount > 0 ? [{ monthly_bill_id: period.id, amount: discountAmount }] : [];
    });
    const amountValidation = validatePaymentAmount(
      amount,
      payableAfterDiscount,
      discountEntries.length > 0,
    );
    if (!amountValidation.ok) {
      addToast({ variant: "warning", title: amountValidation.message });
      return;
    }
    const amountNumber = amountValidation.value;

    const payload: Parameters<typeof createPayment>[0] = {
      member_id: selectedMember.id,
      membership_plan_id: selectedPlanId,
      amount: amountNumber,
      payment_method: method,
      payment_date: paymentDate,
      payment_month: paymentMonth.trim() || null,
      description: null,
      reference: null,
      notes: notes.trim() || null,
      idempotency_key: requestKeyRef.current,
      discounts: discountEntries,
      bill_ids: selectedPeriods.map((period) => period.id),
    };
    pendingSubmissionRef.current = payload;

    try {
      setSubmitting(true);
      const payment = await createPayment(payload);
      addToast({
        variant: "success",
        title: "Payment recorded",
        message: `${formatCurrency(amountNumber)} payment from ${selectedMember.full_name} saved.`,
      });
      onPaymentRecorded();
      setCompletedPaymentId(payment.id);
      pendingSubmissionRef.current = null;
      requestKeyRef.current = crypto.randomUUID();
    } catch (error) {
      addToast({
        variant: "error",
        title: "Payment failed",
        message: error instanceof Error ? error.message : "Could not record payment",
      });
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <>
      <Modal
        isOpen={isOpen}
        onClose={onClose}
        title="Record Payment"
        maxWidthClassName="max-w-4xl lg:max-w-5xl"
        compact
        footer={
          completedPaymentId ? (
            <Button variant="secondary" onClick={onClose}>
              Done
            </Button>
          ) : (
            <>
              <Button variant="secondary" onClick={onClose}>
                Cancel
              </Button>
              <Button
                loading={submitting}
                disabled={customEnabled && (customPending || customBlocked)}
                onClick={handleSubmit}
              >
                {customEnabled
                  ? customPending
                    ? "Calculating..."
                    : customQuoteValid
                      ? `Pay ${formatCurrency(customPreview!.amount)}`
                      : "Pay Coverage"
                  : "Record Payment"}
              </Button>
            </>
          )
        }
      >
        {completedPaymentId ? (
          <div className="py-8 text-center">
            <div className="mb-2 text-lg font-semibold text-green-600">
              {completedCustom
                ? "Coverage Payment Recorded Successfully"
                : "Payment Recorded Successfully"}
            </div>
            {completedCustom && (
              <p className="mb-1 text-sm text-text-primary">
                {formatPeriod(completedCustom.from_date, completedCustom.to_date)} •{" "}
                {completedCustom.days} {completedCustom.days === 1 ? "day" : "days"} covered
              </p>
            )}
            <p className="text-sm text-text-muted">The receipt is ready to view or print.</p>
          </div>
        ) : (
          <div className="space-y-3.5">
            {!selectedMember && (
              <div className="flex flex-col gap-1.5">
                <label className="text-sm font-medium text-text-primary">Member *</label>
                <div className="relative" ref={memberDropdownRef}>
                  <Search
                    size={16}
                    className="absolute left-3 top-1/2 -translate-y-1/2 text-text-muted"
                  />
                  <input
                    type="text"
                    name="payment_member_search"
                    placeholder="Search member by name, number or phone..."
                    value={memberSearch}
                    onFocus={() => setMemberDropdownOpen(true)}
                    onChange={(event) => {
                      setMemberSearch(event.target.value);
                      setMemberDropdownOpen(true);
                    }}
                    className="w-full rounded-md border border-border bg-surface py-2.5 pl-9 pr-3 text-sm text-text-primary placeholder:text-text-muted focus:border-primary focus:ring-1 focus:ring-primary"
                  />
                  {memberDropdownOpen && (
                    <div className="absolute left-0 right-0 top-full z-20 mt-1 max-h-64 overflow-auto rounded-md border border-border bg-surface shadow-lg">
                      {filteredMembers.length === 0 ? (
                        <div className="px-3 py-2 text-sm text-text-muted">No members found</div>
                      ) : (
                        filteredMembers.slice(0, 20).map((member) => (
                          <button
                            type="button"
                            key={member.id}
                            onClick={() => selectMember(member)}
                            className="flex w-full items-center justify-between gap-2 px-3 py-2 text-left text-sm hover:bg-secondary-bg"
                          >
                            <span>
                              <span className="font-medium text-text-primary">
                                {member.full_name}
                              </span>
                              <span className="ml-2 text-xs text-text-muted">
                                {member.member_number}
                              </span>
                            </span>
                          </button>
                        ))
                      )}
                    </div>
                  )}
                </div>
              </div>
            )}

            {selectedMember && (
              <div className="grid grid-cols-[1fr_auto_1fr] items-center gap-3 rounded-xl border border-slate-300 dark:border-slate-700 bg-surface p-3 px-4">
                <div className="flex min-w-0 items-center gap-4">
                  <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-full bg-blue-50 text-base font-bold text-primary">
                    {memberInitials(selectedMember.full_name)}
                  </div>
                  <div className="min-w-0">
                    <div className="truncate text-base font-semibold text-text-primary">
                      {selectedMember.full_name}
                    </div>
                    <div className="text-xs text-text-muted">{selectedMember.member_number}</div>
                    {!initialMemberId && (
                      <button
                        type="button"
                        className="mt-1 text-xs font-medium text-primary hover:underline"
                        onClick={() => {
                          setSelectedMember(null);
                          setMemberSearch("");
                          setSelectedPlanId("");
                          setSummary(null);
                          setAmount("");
                          setDiscounts({});
                        }}
                      >
                        Change member
                      </button>
                    )}
                  </div>
                </div>
                <div className="h-14 w-px bg-slate-300 dark:bg-slate-700" />
                {selectedPlan ? (
                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <div className="text-sm font-medium text-text-muted">Membership Plan</div>
                      <div className="text-base font-semibold text-text-primary">
                        {selectedPlan.name}
                      </div>
                    </div>
                    <div className="text-right">
                      <div className="text-base font-bold text-primary">
                        {formatCurrency(summary?.plan_price ?? selectedPlan.price)}
                      </div>
                      <div className="text-xs text-text-muted">{planCadence(selectedPlan)}</div>
                    </div>
                  </div>
                ) : (
                  <div className="text-sm text-text-muted">
                    {currentPlanLoading
                      ? "Loading membership plan..."
                      : "Select a membership plan below."}
                  </div>
                )}
              </div>
            )}

            {selectedMember && !selectedPlan && !currentPlanLoading && (
              <Select
                label="Membership Plan *"
                options={[
                  { value: "", label: "Select a plan..." },
                  ...plans.map((plan) => ({
                    value: plan.id,
                    label: `${plan.name} — ${formatCurrency(plan.price)} (${plan.duration_days} days)`,
                  })),
                ]}
                value={selectedPlanId}
                onChange={(event) => setSelectedPlanId(event.target.value)}
              />
            )}

            {summaryLoading && !summary && (
              <div className="py-2 text-center text-sm text-text-muted">
                Loading payment details...
              </div>
            )}

            {summaryError && (
              <div
                role="alert"
                className="flex items-center justify-between gap-3 rounded-lg border border-danger/30 bg-danger/5 px-3 py-2 text-xs text-danger"
              >
                <span>{summaryError}</span>
                <button
                  type="button"
                  onClick={() => setSummaryRefreshNonce((nonce) => nonce + 1)}
                  className="shrink-0 rounded-md border border-danger/40 px-2.5 py-1 font-medium text-danger hover:bg-danger/10"
                >
                  Retry
                </button>
              </div>
            )}

            {summary && selectedMember && (
              <div className="overflow-hidden rounded-xl border border-slate-300 dark:border-slate-700 bg-secondary-bg">
                {visibleFields.has("summary") && (
                  <div className="grid grid-cols-[1fr_auto_1.2fr] items-center gap-3 p-3 px-4">
                    <div>
                      <div className="text-sm font-medium text-text-muted">Last Paid</div>
                      {lastPayment ? (
                        <div className="mt-1 flex flex-wrap items-center gap-2">
                          <span className="text-sm font-semibold text-text-primary">
                            {formatDate(lastPayment.payment_date)}
                          </span>
                          <span className="rounded-md bg-green-100 px-2 py-1 text-xs font-semibold text-green-700">
                            {formatCurrency(lastPayment.amount)}
                          </span>
                        </div>
                      ) : (
                        <div className="mt-2 text-sm text-text-muted">No previous payment</div>
                      )}
                      <div className="mt-1.5 text-xs text-text-muted">
                        Days since last payment:{" "}
                        <span className="font-medium text-text-primary">
                          {summary.days_since_last_payment ?? "—"}
                        </span>
                        {" • "}Days left:{" "}
                        <span
                          className={`font-medium ${
                            summary.days_left == null
                              ? "text-text-primary"
                              : summary.days_left < 0
                                ? "text-red-600"
                                : summary.days_left <= 7
                                  ? "text-amber-600"
                                  : "text-emerald-700"
                          }`}
                        >
                          {summary.days_left != null
                            ? summary.days_left < 0
                              ? `Expired ${Math.abs(summary.days_left)}d ago`
                              : `${summary.days_left} days`
                            : "—"}
                        </span>
                      </div>
                    </div>
                    <div className="h-14 w-px bg-slate-300 dark:bg-slate-700" />
                    <div className="flex items-center justify-between gap-4">
                      <div>
                        <div className="text-sm font-medium text-text-muted">Outstanding Due</div>
                        <div
                          className={`text-lg font-bold ${summary.outstanding > 0 ? "text-red-600" : "text-green-600"}`}
                        >
                          {formatCurrency(summary.outstanding)}
                        </div>
                        <div className="text-xs text-text-muted">
                          {customEnabled
                            ? "Custom dates replace overlapping unpaid periods"
                            : `${selectedPeriods.length} of ${tablePeriods.length} selected to pay`}
                          {!customEnabled &&
                            unselectedDuesTotal > 0 &&
                            ` • ${formatCurrency(unselectedDuesTotal)} unpaid`}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => setDetailsOpen((open) => !open)}
                        className="flex shrink-0 items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-primary hover:bg-blue-50"
                        aria-expanded={detailsOpen}
                      >
                        {detailsOpen ? "Hide Details" : "View Details"}
                        {detailsOpen ? <ChevronDown size={17} /> : <ChevronRight size={17} />}
                      </button>
                    </div>
                  </div>
                )}
                {(detailsOpen || !visibleFields.has("summary")) && (
                  <div
                    className={`${visibleFields.has("summary") ? "border-t border-slate-300 dark:border-slate-700 " : ""}bg-surface`}
                  >
                    <div className="p-3 space-y-2.5">
                      {customEnabled && (
                        <div className="flex items-center gap-1.5 rounded-lg border border-blue-200 bg-blue-50/90 p-2.5 text-xs text-blue-800 dark:border-blue-800/40 dark:bg-blue-950/20 dark:text-blue-300">
                          <Info size={15} className="shrink-0 text-blue-600 dark:text-blue-400" />
                          <span>
                            Unpaid periods covered by your custom dates will be replaced by this
                            paid window. Already paid periods cannot be overlapped.
                          </span>
                        </div>
                      )}

                      <div className="overflow-hidden rounded-lg border border-slate-200 dark:border-slate-700">
                        <table className="w-full text-left text-sm border-collapse">
                          <thead className="border-b border-slate-300 dark:border-slate-700 bg-slate-100 dark:bg-slate-800 text-xs font-semibold uppercase tracking-wider text-slate-600 dark:text-slate-300">
                            <tr>
                              <th
                                scope="col"
                                className="w-10 px-3 py-2.5 text-center border-r border-slate-200 dark:border-slate-700"
                              >
                                <input
                                  type="checkbox"
                                  checked={isAllSelected}
                                  disabled={customEnabled || tablePeriods.length === 0}
                                  ref={(el) => {
                                    if (el) {
                                      el.indeterminate =
                                        selectedPeriods.length > 0 &&
                                        selectedPeriods.length < tablePeriods.length;
                                    }
                                  }}
                                  onChange={() => {
                                    if (isAllSelected) {
                                      pendingSubmissionRef.current = null;
                                      setSelectedBillIds(new Set());
                                      setAmount("0");
                                    } else {
                                      selectAllBills();
                                    }
                                  }}
                                  className="h-4 w-4 rounded border-slate-300 text-primary focus:ring-primary"
                                  title={isAllSelected ? "Deselect all" : "Select all"}
                                />
                              </th>
                              <th
                                scope="col"
                                className="px-4 py-2.5 text-left whitespace-nowrap border-r border-slate-200 dark:border-slate-700"
                              >
                                Period
                              </th>
                              <th
                                scope="col"
                                className="px-3 py-2.5 text-center whitespace-nowrap border-r border-slate-200 dark:border-slate-700"
                              >
                                Status
                              </th>
                              <th
                                scope="col"
                                className="px-4 py-2.5 text-right whitespace-nowrap border-r border-slate-200 dark:border-slate-700"
                              >
                                Due Amount
                              </th>
                              <th
                                scope="col"
                                className="px-4 py-2.5 text-right whitespace-nowrap border-r border-slate-200 dark:border-slate-700"
                              >
                                Discount (PKR)
                              </th>
                              <th scope="col" className="px-4 py-2.5 text-right whitespace-nowrap">
                                Net Payable
                              </th>
                            </tr>
                          </thead>
                          <tbody className="divide-y divide-slate-200 dark:divide-slate-700">
                            {tablePeriods.map((period) => {
                              const periodLabel = formatPeriod(
                                period.period_start,
                                period.period_end,
                              );
                              const isSelected = !customEnabled && selectedBillIds.has(period.id);
                              const discountValue = discounts[period.id];
                              const discountNumber = discountValue
                                ? Math.floor(Number(discountValue)) || 0
                                : 0;
                              const dueAfter = Math.max(
                                0,
                                period.remaining_amount - discountNumber,
                              );
                              const isWaived =
                                discountNumber === period.remaining_amount &&
                                period.remaining_amount > 0;

                              const badgeClass =
                                period.displayStatus === "PARTIALLY_PAID"
                                  ? "bg-amber-100 text-amber-800 dark:bg-amber-900/40 dark:text-amber-300"
                                  : period.displayStatus === "CURRENT"
                                    ? "bg-blue-100 text-blue-800 dark:bg-blue-900/40 dark:text-blue-300"
                                    : period.displayStatus === "UPCOMING"
                                      ? "bg-indigo-100 text-indigo-800 dark:bg-indigo-900/40 dark:text-indigo-300"
                                      : "bg-red-100 text-red-800 dark:bg-red-900/40 dark:text-red-300";

                              const badgeLabel =
                                period.displayStatus === "PARTIALLY_PAID"
                                  ? "Partially paid"
                                  : period.displayStatus === "CURRENT"
                                    ? "Current"
                                    : period.displayStatus === "UPCOMING"
                                      ? "Upcoming"
                                      : "Due";

                              return (
                                <tr
                                  key={period.id}
                                  onClick={() => {
                                    if (!customEnabled) {
                                      toggleBillSelection(period.id);
                                    }
                                  }}
                                  className={`transition-colors ${customEnabled
                                    ? "cursor-default bg-slate-50/60 opacity-60 dark:bg-slate-900/30"
                                    : !isSelected
                                      ? "cursor-pointer bg-slate-50/60 opacity-75 hover:opacity-100 dark:bg-slate-900/30"
                                      : isWaived
                                        ? "cursor-pointer bg-green-50/50 dark:bg-green-950/20"
                                        : "cursor-pointer hover:bg-slate-50 dark:hover:bg-slate-800/40"
                                    }`}
                                >
                                  <td
                                    className="px-3 py-2 text-center border-r border-slate-200 dark:border-slate-700"
                                    onClick={(e) => e.stopPropagation()}
                                  >
                                    <input
                                      type="checkbox"
                                      checked={isSelected}
                                      disabled={customEnabled}
                                      aria-label={`Select period ${periodLabel}`}
                                      onChange={() => toggleBillSelection(period.id)}
                                      className="h-4 w-4 rounded border-slate-300 text-primary focus:ring-primary"
                                    />
                                  </td>
                                  <td className="px-4 py-2 font-medium text-text-primary whitespace-nowrap border-r border-slate-200 dark:border-slate-700">
                                    <div className="flex items-center gap-2">
                                      <span>{periodLabel}</span>
                                      {period.isCurrent && (
                                        <span className="rounded bg-emerald-100 dark:bg-emerald-950/40 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-800 dark:text-emerald-300">
                                          Current
                                        </span>
                                      )}
                                    </div>
                                  </td>
                                  <td className="px-3 py-2 text-center whitespace-nowrap border-r border-slate-200 dark:border-slate-700">
                                    <span
                                      className={`inline-flex items-center rounded-md px-2 py-0.5 text-xs font-semibold ${badgeClass}`}
                                    >
                                      {badgeLabel}
                                    </span>
                                  </td>
                                  <td className="px-4 py-2 text-right font-semibold text-text-primary whitespace-nowrap border-r border-slate-200 dark:border-slate-700">
                                    {formatCurrency(period.remaining_amount)}
                                  </td>
                                  <td
                                    className="px-4 py-2 text-right whitespace-nowrap border-r border-slate-200 dark:border-slate-700"
                                    onClick={(e) => e.stopPropagation()}
                                  >
                                    <div className="flex items-center justify-end gap-1">
                                      <input
                                        type="number"
                                        inputMode="numeric"
                                        min={0}
                                        max={period.remaining_amount}
                                        value={discountValue ?? ""}
                                        disabled={!isSelected || customEnabled}
                                        aria-label={`Discount for ${periodLabel}`}
                                        onChange={(event) =>
                                          handleDiscountChange(period.id, event.target.value)
                                        }
                                        placeholder="0"
                                        className={`w-24 rounded-md border px-2.5 py-1 text-right text-sm transition-colors focus:ring-1 ${!isSelected
                                          ? "border-slate-200 bg-slate-100 dark:bg-slate-800 text-slate-400 cursor-not-allowed"
                                          : discountNumber > 0
                                            ? "border-green-500 bg-green-50/50 text-green-700 font-semibold focus:border-green-600 focus:ring-green-600 dark:border-green-600 dark:bg-green-950/30 dark:text-green-300"
                                            : "border-slate-300 dark:border-slate-600 bg-surface text-text-primary placeholder:text-text-muted focus:border-primary focus:ring-primary"
                                          }`}
                                      />
                                    </div>
                                  </td>
                                  <td className="px-4 py-2 text-right font-semibold whitespace-nowrap">
                                    {customEnabled ? (
                                      <span className="text-xs font-semibold text-slate-500 dark:text-slate-400">
                                        Reference only
                                      </span>
                                    ) : isSelected ? (
                                      <span
                                        className={
                                          dueAfter === 0
                                            ? "text-slate-400 font-normal"
                                            : "text-primary dark:text-emerald-400 font-bold"
                                        }
                                      >
                                        {formatCurrency(dueAfter)}
                                      </span>
                                    ) : period.isDueByDefault ? (
                                      <span className="text-xs font-semibold text-amber-600 dark:text-amber-400">
                                        Excluded (Unpaid)
                                      </span>
                                    ) : (
                                      <span className="text-xs font-medium text-slate-500 dark:text-slate-400">
                                        Not selected
                                      </span>
                                    )}
                                  </td>
                                </tr>
                              );
                            })}
                          </tbody>
                          {!customEnabled && (
                            <tfoot>
                              <tr className="border-t-2 border-slate-300 dark:border-slate-700 bg-slate-100/90 dark:bg-slate-800 text-sm font-semibold">
                                <td
                                  colSpan={3}
                                  className="px-4 py-2.5 text-slate-700 dark:text-slate-300 border-r border-slate-200 dark:border-slate-700"
                                >
                                  Selected Total ({selectedPeriods.length} of {tablePeriods.length}{" "}
                                  {tablePeriods.length === 1 ? "period" : "periods"})
                                </td>
                                <td className="px-4 py-2.5 text-right text-text-primary whitespace-nowrap border-r border-slate-200 dark:border-slate-700">
                                  {formatCurrency(
                                    selectedPeriods.reduce((s, p) => s + p.remaining_amount, 0),
                                  )}
                                </td>
                                <td className="px-4 py-2.5 text-right whitespace-nowrap border-r border-slate-200 dark:border-slate-700">
                                  {totalDiscount > 0 ? (
                                    <span className="text-green-700 dark:text-green-400">
                                      -{formatCurrency(totalDiscount)}
                                    </span>
                                  ) : (
                                    <span className="text-slate-400 font-normal">—</span>
                                  )}
                                </td>
                                <td className="px-4 py-2.5 text-right font-bold text-primary whitespace-nowrap">
                                  {formatCurrency(payableAfterDiscount)}
                                </td>
                              </tr>
                            </tfoot>
                          )}
                        </table>
                      </div>

                      <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
                        <button
                          type="button"
                          disabled={customEnabled}
                          onClick={() => setUpcomingCount((count) => count + 1)}
                          className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-primary hover:bg-blue-50 disabled:cursor-not-allowed disabled:opacity-50 dark:hover:bg-blue-950/30"
                        >
                          <Plus size={14} />
                          Add upcoming period
                        </button>
                        {(hasOpenMembership || customEnabled) && (
                          <button
                            type="button"
                            onClick={() => toggleCustom(!customEnabled)}
                            className="inline-flex items-center gap-1.5 rounded-md border border-primary/40 bg-primary/10 px-3 py-1.5 text-xs font-semibold text-primary hover:bg-primary/15 transition-colors"
                          >
                            <Calendar size={14} />
                            {customEnabled
                              ? "← Back to period selection"
                              : "Need custom dates / partial days?"}
                          </button>
                        )}
                      </div>

                      {!customEnabled &&
                        selectedPeriods.some((p) => p.id.startsWith("upcoming:")) &&
                        Number.isInteger(Number(amount.trim())) &&
                        Number(amount.trim()) < payableAfterDiscount && (
                          <div className="flex items-center gap-1.5 rounded-lg bg-blue-50/90 dark:bg-blue-950/20 border border-blue-200 dark:border-blue-800/40 p-2.5 text-xs text-blue-800 dark:text-blue-300">
                            <Info size={15} className="shrink-0 text-blue-600 dark:text-blue-400" />
                            <span>
                              Paying less than {formatCurrency(payableAfterDiscount)} will leave{" "}
                              <strong>
                                {formatCurrency(payableAfterDiscount - Number(amount.trim()))}
                              </strong>{" "}
                              unpaid across the selected periods (including any newly booked
                              upcoming periods).
                            </span>
                          </div>
                        )}

                      {!customEnabled && unselectedDuePeriods.length > 0 && (
                        <div className="flex items-center gap-1.5 rounded-lg bg-amber-50/90 dark:bg-amber-950/20 border border-amber-200 dark:border-amber-800/40 p-2.5 text-xs text-amber-800 dark:text-amber-300">
                          <Info size={15} className="shrink-0 text-amber-600 dark:text-amber-400" />
                          <span>
                            <strong>
                              {unselectedDuePeriods.length} unmarked{" "}
                              {unselectedDuePeriods.length === 1 ? "period" : "periods"}
                            </strong>{" "}
                            ({formatCurrency(unselectedDuesTotal)}) will remain outstanding as Due.
                          </span>
                        </div>
                      )}
                    </div>
                  </div>
                )}
              </div>
            )}

            {summary && selectedMember && selectedPlanId && customEnabled && (
              <div className="space-y-2.5 rounded-xl border border-slate-300 bg-secondary-bg p-3 px-4 dark:border-slate-700">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-sm font-medium text-text-primary">
                    Custom coverage window (partial / custom dates)
                  </span>
                  <button
                    type="button"
                    onClick={() => toggleCustom(false)}
                    className="text-xs font-medium text-primary hover:underline"
                  >
                    Use period table instead
                  </button>
                </div>
                <p className="text-xs text-text-muted">
                  Cover custom dates at the member&apos;s monthly fee. The window cannot overlap a
                  paid or partially paid period; untouched unpaid bills in or after this range will
                  be reset to follow the new end date.
                </p>
                <div className="grid grid-cols-2 gap-3">
                  <div className="flex flex-col gap-1.5">
                    <label htmlFor="custom_from" className="text-xs font-medium text-text-muted">
                      From
                    </label>
                    <input
                      id="custom_from"
                      name="custom_from"
                      type="date"
                      aria-required="true"
                      value={customFrom}
                      onChange={(event) => setCustomFrom(event.target.value)}
                      className="w-full rounded-md border border-border bg-surface px-3 py-2 text-sm text-text-primary focus:border-primary focus:ring-1 focus:ring-primary"
                    />
                  </div>
                  <div className="flex flex-col gap-1.5">
                    <label htmlFor="custom_to" className="text-xs font-medium text-text-muted">
                      To
                    </label>
                    <input
                      id="custom_to"
                      name="custom_to"
                      type="date"
                      aria-required="true"
                      value={customTo}
                      onChange={(event) => setCustomTo(event.target.value)}
                      className="w-full rounded-md border border-border bg-surface px-3 py-2 text-sm text-text-primary focus:border-primary focus:ring-1 focus:ring-primary"
                    />
                  </div>
                </div>

                {customError && (
                  <div className="rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-xs text-danger">
                    {customError}
                  </div>
                )}

                {customLoading && (
                  <div className="text-xs text-text-muted">Calculating coverage...</div>
                )}

                {customQuoteValid && !customLoading && !customError && (
                  <div className="space-y-1 rounded-lg bg-surface p-2.5 text-xs">
                    <div className="flex justify-between">
                      <span className="text-text-muted">Coverage:</span>
                      <span className="font-medium text-text-primary">
                        {formatPeriod(customPreview.from_date, customPreview.to_date)}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-text-muted">Next cycle starts:</span>
                      <span className="font-medium text-emerald-700 dark:text-emerald-400">
                        {formatDate(addDays(customPreview.to_date, 1))}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-text-muted">Days:</span>
                      <span className="text-text-primary">
                        {customPreview.days} of {customPreview.billing_cycle_days}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-text-muted">Monthly fee:</span>
                      <span className="text-text-primary">
                        {formatCurrency(customPreview.agreed_fee)}
                      </span>
                    </div>
                    <div className="flex justify-between border-t border-border pt-1.5 font-semibold">
                      <span className="text-text-muted">Total:</span>
                      <span className="text-primary">{formatCurrency(customPreview.amount)}</span>
                    </div>
                  </div>
                )}
              </div>
            )}

            <PaymentFormFields
              visibleFields={visibleFields}
              amount={customEnabled ? (customQuoteValid ? String(customPreview!.amount) : "") : amount}
              onAmountChange={handleAmountInput}
              amountMax={customEnabled && customQuoteValid ? customPreview!.amount : undefined}
              readOnlyAmount={customEnabled}
              method={method}
              onMethodChange={(value) => {
                pendingSubmissionRef.current = null;
                setMethod(value);
              }}
              paymentDate={paymentDate}
              onPaymentDateChange={(value) => {
                pendingSubmissionRef.current = null;
                setPaymentDate(value);
              }}
              paymentMonth={paymentMonth}
              onPaymentMonthChange={(value) => {
                pendingSubmissionRef.current = null;
                setPaymentMonth(value);
              }}
              notes={notes}
              onNotesChange={(value) => {
                pendingSubmissionRef.current = null;
                setNotes(value);
              }}
            />
          </div>
        )}
      </Modal>

      <ReceiptPreview
        isOpen={!!completedPaymentId}
        onClose={() => {
          setCompletedPaymentId(null);
          onClose();
        }}
        paymentId={completedPaymentId}
      />
    </>
  );
}
