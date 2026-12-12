import { jsPDF } from "jspdf";
import { invokeCommand } from "./tauri";
import type {
  ExpenseReport,
  FinancialReport,
  MembershipStatusReport,
  PaymentReport,
  InventoryReport,
  SupplierReport,
} from "./api/reports";

// In-System Exact Theme Palette
const BRAND_GREEN: [number, number, number] = [23, 97, 63]; // #17613f (System primary)
const TEXT_PRIMARY: [number, number, number] = [17, 24, 39]; // #111827 (text-text-primary)
const TEXT_MUTED: [number, number, number] = [102, 112, 133]; // #667085 (text-text-muted)
const BORDER_COLOR: [number, number, number] = [217, 222, 219]; // #d9dedb (border-border)
const BORDER_LIGHT: [number, number, number] = [237, 241, 238]; // #edf1ee
const BG_CARD_HEADER: [number, number, number] = [250, 251, 250]; // #fafbfa (In-system card header)
const BG_TABLE_HEADER: [number, number, number] = [243, 245, 243]; // #f3f5f3 (In-system table header)
const BG_ROW_ALT: [number, number, number] = [251, 252, 251]; // #fbfcfb
const BG_SURFACE: [number, number, number] = [255, 255, 255]; // #ffffff
const EMERALD_TEXT: [number, number, number] = [21, 128, 61]; // #15803d (emerald-700)
const RED_TEXT: [number, number, number] = [220, 38, 38]; // #dc2626 (red-600)
const AMBER_TEXT: [number, number, number] = [180, 83, 9]; // #b45309 (amber-700)
const BLUE_TEXT: [number, number, number] = [29, 78, 216]; // #1d4ed8 (blue-700)
const TEAL_TEXT: [number, number, number] = [15, 118, 110]; // #0f766e (teal-700)
const PURPLE_TEXT: [number, number, number] = [126, 34, 206]; // #7e22ce (purple-700)

const MARGIN = 18;
const BOTTOM_MARGIN = 16;
const ROW_HEIGHT = 6.2;

interface PdfColumn {
  header: string;
  width: number;
  align?: "left" | "right" | "center";
}

interface CellData {
  text: string;
  badge?: "active" | "danger" | "warning" | "info" | "neutral";
  color?: [number, number, number];
  bold?: boolean;
}

type RowCell = string | CellData;

function fmt(amount: number): string {
  return `Rs. ${amount.toLocaleString("en-US")}`;
}

export interface SavePdfResult {
  mode: string;
  path: string | null;
  message: string;
}

async function savePdf(payload: string, name: string): Promise<SavePdfResult> {
  return invokeCommand<SavePdfResult>("save_pdf_bytes", {
    payload,
    suggestedName: name,
  });
}

function uint8(buffer: ArrayBuffer): string {
  const chunks: string[] = [];
  const bytes = new Uint8Array(buffer);
  for (let i = 0; i < bytes.length; i += 0x8000) {
    chunks.push(String.fromCharCode.apply(null, Array.from(bytes.subarray(i, i + 0x8000))));
  }
  return btoa(chunks.join(""));
}

export interface ReportPdfData {
  financial: FinancialReport;
  payment: PaymentReport;
  expense: ExpenseReport;
  membership_status: MembershipStatusReport;
  inventory?: InventoryReport;
  supplier?: SupplierReport;
  activeTab?: string;
  gymName?: string;
  dateFrom?: string;
  dateTo?: string;
}

export async function renderReportPdf(data: ReportPdfData): Promise<SavePdfResult> {
  const pdf = new jsPDF({ unit: "mm", format: "a4" });
  const tab = data.activeTab || "all";
  const snapshotLabel =
    tab === "memberships" ? "Current membership snapshot" : undefined;
  let y = drawDocumentHeader(
    pdf,
    data.dateFrom,
    data.dateTo,
    data.gymName,
    snapshotLabel,
  );

  const showAll = tab === "all";

  // ── TOP KPI DASHBOARDS (matching in-system StatCard rows) ──
  if (showAll) {
    y = drawKpiGroup(pdf, y, "Financials & Memberships", [
      {
        label: "Total Revenue",
        value: fmt(data.financial.total_revenue),
        helper: `${data.financial.payment_count} payments collected`,
        color: EMERALD_TEXT,
      },
      {
        label: "Admission Fees",
        value: fmt(data.financial.admission_fee_revenue ?? 0),
        helper: `${data.financial.admission_fee_count ?? 0} new admission(s)`,
        color: BLUE_TEXT,
      },
      {
        label: "Total Expenses",
        value: fmt(data.financial.total_expenses),
        helper: `${data.financial.expense_count} expenses logged`,
        color: RED_TEXT,
      },
      {
        label: "Net Income",
        value: fmt(data.financial.net_income),
        helper: data.financial.net_income >= 0 ? "Positive cashflow" : "Operating deficit",
        color: data.financial.net_income >= 0 ? EMERALD_TEXT : RED_TEXT,
      },
      {
        label: "Active Members",
        value: `${data.membership_status.active.length}`,
        helper: `${data.membership_status.expiring_soon.length} expiring soon`,
        color: TEAL_TEXT,
      },
      {
        label: "Total Transactions",
        value: `${
          data.financial.payment_count +
          data.financial.expense_count +
          (data.inventory ? data.inventory.period_sales_count : 0)
        }`,
        helper: "Combined operations",
        color: PURPLE_TEXT,
      },
    ]);
  }

  if (tab === "financial" && !showAll) {
    y = drawKpiGroup(pdf, y, "Financial Summary", [
      {
        label: "Total Revenue",
        value: fmt(data.financial.total_revenue),
        helper: `${data.financial.payment_count} payments collected`,
        color: EMERALD_TEXT,
      },
      {
        label: "Admission Fees",
        value: fmt(data.financial.admission_fee_revenue ?? 0),
        helper: `${data.financial.admission_fee_count ?? 0} new admission(s)`,
        color: BLUE_TEXT,
      },
      {
        label: "Total Payments Count",
        value: `${data.payment.total_count}`,
        helper: "Individual payment records",
        color: BLUE_TEXT,
      },
      {
        label: "Net Income",
        value: fmt(data.financial.net_income),
        helper: data.financial.net_income >= 0 ? "Positive cashflow" : "Operating deficit",
        color: data.financial.net_income >= 0 ? EMERALD_TEXT : RED_TEXT,
      },
      {
        label: "Average Payment",
        value:
          data.payment.total_count > 0
            ? fmt(Math.round(data.payment.total_amount / data.payment.total_count))
            : fmt(0),
        helper: "Per transaction",
        color: PURPLE_TEXT,
      },
    ]);
  }

  if (tab === "expenses" && !showAll) {
    y = drawKpiGroup(pdf, y, "Expenses Summary", [
      {
        label: "Total Expenses",
        value: fmt(data.financial.total_expenses),
        helper: `${data.financial.expense_count} expenses logged`,
        color: RED_TEXT,
      },
      {
        label: "Expense Entries",
        value: `${data.expense.total_count}`,
        helper: "Recorded entries",
        color: PURPLE_TEXT,
      },
      {
        label: "Average Expense",
        value:
          data.expense.total_count > 0
            ? fmt(Math.round(data.expense.total_amount / data.expense.total_count))
            : fmt(0),
        helper: "Per expense entry",
        color: BLUE_TEXT,
      },
    ]);
  }

  if (tab === "memberships" && !showAll) {
    y = drawKpiGroup(pdf, y, "Membership Summary", [
      {
        label: "Active Memberships",
        value: `${data.membership_status.active.length}`,
        helper: "Currently valid",
        color: EMERALD_TEXT,
      },
      {
        label: "Expiring Soon",
        value: `${data.membership_status.expiring_soon.length}`,
        helper: "Within 7 days",
        color: AMBER_TEXT,
      },
      {
        label: "Expired Members",
        value: `${data.membership_status.expired.length}`,
        helper: "Needs renewal",
        color: RED_TEXT,
      },
    ]);
  }

  if ((showAll || tab === "inventory") && data.inventory) {
    y = drawKpiGroup(pdf, y, "Inventory & Stock", [
      {
        label: "Total Stock Items",
        value: `${data.inventory.total_items}`,
        helper: `${data.inventory.total_stock_units} physical units`,
        color: BLUE_TEXT,
      },
      {
        label: "Inventory Cost Value",
        value: fmt(data.inventory.inventory_cost_value),
        helper: `Retail: ${fmt(data.inventory.inventory_retail_value)}`,
        color: EMERALD_TEXT,
      },
      {
        label: "Stock Health Alerts",
        value: `${data.inventory.low_stock_count} Low / ${data.inventory.out_of_stock_count} Out`,
        helper:
          data.inventory.out_of_stock_count > 0 || data.inventory.low_stock_count > 0
            ? "Reorder recommended"
            : "Stock levels healthy",
        color:
          data.inventory.out_of_stock_count > 0
            ? RED_TEXT
            : data.inventory.low_stock_count > 0
              ? AMBER_TEXT
              : EMERALD_TEXT,
      },
      {
        label: "Period Supplement Sales",
        value: fmt(data.inventory.period_sales_revenue),
        helper: `${data.inventory.period_sales_count} sales | Profit: ${fmt(data.inventory.period_sales_profit)}`,
        color: PURPLE_TEXT,
      },
    ]);
  }

  if ((showAll || tab === "suppliers") && data.supplier) {
    y = drawKpiGroup(pdf, y, "Suppliers & Dues", [
      {
        label: "Registered Suppliers",
        value: `${data.supplier.total_suppliers}`,
        helper: `${data.supplier.suppliers_with_dues} with outstanding balance`,
        color: BLUE_TEXT,
      },
      {
        label: "Total Purchased",
        value: fmt(data.supplier.total_purchases_amount),
        helper: `Total paid: ${fmt(data.supplier.total_paid_amount)}`,
        color: EMERALD_TEXT,
      },
      {
        label: "Outstanding Supplier Dues",
        value: fmt(data.supplier.total_dues_amount),
        helper:
          data.supplier.total_dues_amount > 0
            ? `${data.supplier.suppliers_with_dues} suppliers have pending balance`
            : "All accounts fully cleared",
        color: data.supplier.total_dues_amount > 0 ? AMBER_TEXT : EMERALD_TEXT,
      },
      {
        label: "Total Paid to Suppliers",
        value: fmt(data.supplier.total_paid_amount),
        helper: "Supplier payments logged",
        color: PURPLE_TEXT,
      },
    ]);
  }

  // ── SECTION TABLES (matching in-system card tables) ──

  // 1. Payments Collected Table
  if (showAll || tab === "financial") {
    y = drawCardTable(
      pdf,
      y,
      `Payments Collected (${data.payment.total_count})`,
      { text: `Total: ${fmt(data.payment.total_amount)}`, color: EMERALD_TEXT },
      [
        { header: "Date", width: 28 },
        { header: "Receipt #", width: 28 },
        { header: "Member", width: 45 },
        { header: "Method", width: 33 },
        { header: "Amount", width: 40, align: "right" },
      ],
      data.payment.payments.map((p) => [
        p.payment_date,
        p.receipt_number,
        { text: p.member_name, bold: true },
        { text: p.payment_method, badge: "info" },
        { text: fmt(p.amount), bold: true, color: TEXT_PRIMARY },
      ]),
      "No payments found for the selected time range.",
    );
  }

  // 2. Operating Expenses Table
  if (showAll || tab === "expenses") {
    y = drawCardTable(
      pdf,
      y,
      `Operating Expenses (${data.expense.total_count})`,
      { text: `Total: ${fmt(data.expense.total_amount)}`, color: RED_TEXT },
      [
        { header: "Date", width: 28 },
        { header: "Category", width: 44 },
        { header: "Description", width: 62 },
        { header: "Amount", width: 40, align: "right" },
      ],
      data.expense.expenses.map((e) => [
        e.date,
        { text: e.category, badge: "neutral" },
        e.description || "—",
        { text: fmt(e.amount), bold: true, color: RED_TEXT },
      ]),
      "No expenses found for the selected time range.",
    );
  }

  // 3. Active Memberships Table
  if (showAll || tab === "memberships") {
    y = drawCardTable(
      pdf,
      y,
      `Active Memberships (${data.membership_status.active.length})`,
      undefined,
      [
        { header: "Member #", width: 32 },
        { header: "Name", width: 50 },
        { header: "Phone", width: 35 },
        { header: "Plan", width: 35 },
        { header: "Expiry", width: 22, align: "center" },
      ],
      data.membership_status.active.map((m) => [
        m.member_number,
        { text: m.full_name, bold: true },
        m.phone || "—",
        m.plan_name || "—",
        { text: m.expiry_date || "—", badge: "active" },
      ]),
      "No active members recorded.",
    );
  }

  // 4. Inventory & Stock Tables
  if ((showAll || tab === "inventory") && data.inventory) {
    y = drawCardTable(
      pdf,
      y,
      `Inventory Stock Status (${data.inventory.items.length})`,
      { text: `Cost Value: ${fmt(data.inventory.inventory_cost_value)}`, color: EMERALD_TEXT },
      [
        { header: "Item Name", width: 32 },
        { header: "Category", width: 22 },
        { header: "Brand", width: 18 },
        { header: "Stock", width: 20, align: "right" },
        { header: "Cost", width: 20, align: "right" },
        { header: "Price", width: 20, align: "right" },
        { header: "Cost Value", width: 22, align: "right" },
        { header: "Status", width: 20, align: "center" },
      ],
      data.inventory.items.map((it) => {
        const badgeVariant =
          it.stock_status === "out_of_stock"
            ? "danger"
            : it.stock_status === "low_stock"
              ? "warning"
              : "active";
        return [
          { text: it.name, bold: true },
          { text: it.category, badge: "neutral" },
          it.brand || "—",
          `${it.stock_quantity} ${it.unit}`,
          fmt(it.cost_price),
          fmt(it.selling_price),
          { text: fmt(it.stock_value_cost), bold: true, color: EMERALD_TEXT },
          { text: it.stock_status.replace(/_/g, " "), badge: badgeVariant },
        ];
      }),
      "No inventory items match the current filters.",
    );

    if (data.inventory.sales && data.inventory.sales.length > 0) {
      y = drawCardTable(
        pdf,
        y,
        `Period POS Sales (${data.inventory.sales.length} transactions)`,
        {
          text: `Revenue: ${fmt(data.inventory.period_sales_revenue)} | Profit: ${fmt(data.inventory.period_sales_profit)}`,
          color: PURPLE_TEXT,
        },
        [
          { header: "Date", width: 22 },
          { header: "Invoice #", width: 22 },
          { header: "Customer", width: 28 },
          { header: "Item", width: 30 },
          { header: "Qty", width: 12, align: "right" },
          { header: "Amount", width: 20, align: "right" },
          { header: "Profit", width: 20, align: "right" },
          { header: "Method", width: 20, align: "center" },
        ],
        data.inventory.sales.map((s) => [
          s.sale_date ? s.sale_date.split("T")[0] : "-",
          s.invoice_number,
          { text: s.customer_name, bold: true },
          `${s.item_name} (${s.item_unit})`,
          String(s.quantity),
          { text: fmt(s.total_amount), bold: true },
          { text: fmt(s.profit), bold: true, color: EMERALD_TEXT },
          { text: s.payment_method, badge: "info" },
        ]),
        "No POS sales recorded for this period.",
      );
    }
  }

  // 5. Suppliers & Dues Tables
  if ((showAll || tab === "suppliers") && data.supplier) {
    y = drawCardTable(
      pdf,
      y,
      `Supplier Balances & Dues (${data.supplier.suppliers.length} suppliers)`,
      { text: `Total Dues: ${fmt(data.supplier.total_dues_amount)}`, color: data.supplier.total_dues_amount > 0 ? AMBER_TEXT : EMERALD_TEXT },
      [
        { header: "Supplier Name", width: 34 },
        { header: "Company", width: 26 },
        { header: "Phone", width: 26 },
        { header: "Purchased", width: 24, align: "right" },
        { header: "Paid", width: 22, align: "right" },
        { header: "Due", width: 22, align: "right" },
        { header: "Status", width: 20, align: "center" },
      ],
      data.supplier.suppliers.map((s) => [
        { text: s.name, bold: true },
        s.company || "—",
        s.phone || "—",
        fmt(s.total_purchased),
        { text: fmt(s.total_paid), bold: true, color: EMERALD_TEXT },
        {
          text: fmt(s.total_due),
          bold: s.total_due > 0,
          color: s.total_due > 0 ? AMBER_TEXT : TEXT_MUTED,
        },
        { text: s.total_due > 0 ? "Due Pending" : "Cleared", badge: s.total_due > 0 ? "warning" : "active" },
      ]),
      "No suppliers recorded.",
    );

    if (data.supplier.purchases && data.supplier.purchases.length > 0) {
      const periodPurchasesTotal = data.supplier.purchases.reduce(
        (sum, purchase) => sum + purchase.total_amount,
        0,
      );
      y = drawCardTable(
        pdf,
        y,
        `Period Purchases Log (${data.supplier.purchases.length} invoices)`,
        { text: `Total Amount: ${fmt(periodPurchasesTotal)}`, color: EMERALD_TEXT },
        [
          { header: "Date", width: 20 },
          { header: "Invoice #", width: 20 },
          { header: "Supplier", width: 22 },
          { header: "Item", width: 22 },
          { header: "Qty", width: 10, align: "right" },
          { header: "Unit Cost", width: 15, align: "right" },
          { header: "Total", width: 17, align: "right" },
          { header: "Paid", width: 17, align: "right" },
          { header: "Due", width: 17, align: "right" },
          { header: "Status", width: 14, align: "center" },
        ],
        data.supplier.purchases.map((p) => {
          const badgeVariant =
            p.payment_status === "paid"
              ? "active"
              : p.payment_status === "partial"
                ? "warning"
                : "danger";
          return [
            p.purchase_date ? p.purchase_date.split("T")[0] : "-",
            p.invoice_number,
            { text: p.supplier_name, bold: true },
            p.item_name,
            String(p.quantity),
            fmt(p.unit_cost),
            { text: fmt(p.total_amount), bold: true },
            { text: fmt(p.paid_amount), bold: true, color: EMERALD_TEXT },
            {
              text: fmt(p.due_amount),
              color: p.due_amount > 0 ? AMBER_TEXT : TEXT_MUTED,
              bold: p.due_amount > 0,
            },
            { text: p.payment_status, badge: badgeVariant },
          ];
        }),
        "No supplier purchases recorded for this period.",
      );
    }
  }

  addPageFooters(pdf, data.gymName);

  const bytes = pdf.output("arraybuffer");
  const dateLabel =
    data.dateFrom || data.dateTo
      ? `${data.dateFrom || "start"}-to-${data.dateTo || "now"}`
      : "all-time";
  return savePdf(uint8(bytes), `GymReport-${dateLabel.replace(/[^a-zA-Z0-9-_]/g, "_")}`);
}

function drawDocumentHeader(
  pdf: jsPDF,
  dateFrom?: string,
  dateTo?: string,
  gymName?: string,
  rangeOverride?: string,
): number {
  const pageWidth = pdf.internal.pageSize.getWidth();
  const cWidth = contentWidth(pdf);
  const range =
    rangeOverride ??
    (dateFrom && dateTo
      ? `${dateFrom} to ${dateTo}`
      : dateFrom
        ? `From ${dateFrom}`
        : dateTo
          ? `Until ${dateTo}`
          : "All historical records");

  // Top accent bar in System Primary Green
  pdf.setFillColor(...BRAND_GREEN);
  pdf.rect(0, 0, pageWidth, 2.5, "F");

  // Title: Gym Name or "Reports"
  const title = gymName ? gymName : "Reports";
  pdf.setFont("helvetica", "bold");
  pdf.setFontSize(18);
  pdf.setTextColor(...TEXT_PRIMARY);
  pdf.text(fitText(pdf, title, cWidth - 65), MARGIN, 15);

  // Subtitle matching in-system description, reserving room for the
  // generated timestamp on the same line.
  const genStr = `Generated: ${new Date().toLocaleDateString("en-GB")}`;
  pdf.setFont("helvetica", "normal");
  pdf.setFontSize(7.5);
  pdf.setTextColor(...TEXT_MUTED);
  const genWidth = pdf.getTextWidth(genStr);
  pdf.text(genStr, pageWidth - MARGIN, 21, { align: "right" });

  pdf.setFontSize(8.5);
  pdf.text(
    fitText(
      pdf,
      "Financial summaries, payment logs, operating expenses, active memberships, inventory stock valuation, and supplier dues.",
      cWidth - genWidth - 4,
    ),
    MARGIN,
    21,
  );

  // Right-side Date Range Pill (matching in-system date preset chip)
  const pillW = 60;
  const pillH = 7.5;
  const pillX = pageWidth - MARGIN - pillW;
  const pillY = 9.5;

  pdf.setFillColor(243, 244, 243); // secondary-bg
  pdf.setDrawColor(...BORDER_COLOR);
  pdf.setLineWidth(0.25);
  pdf.roundedRect(pillX, pillY, pillW, pillH, 1.5, 1.5, "FD");

  pdf.setFont("helvetica", "bold");
  pdf.setFontSize(7.8);
  pdf.setTextColor(...BRAND_GREEN);
  pdf.text(fitText(pdf, range, pillW - 4), pillX + pillW / 2, pillY + 4.9, {
    align: "center",
  });

  // Generated timestamp is drawn above alongside the subtitle.

  // Subtle separator line
  pdf.setDrawColor(...BORDER_COLOR);
  pdf.setLineWidth(0.25);
  pdf.line(MARGIN, 25, pageWidth - MARGIN, 25);

  return 31;
}

function drawKpiGroup(
  pdf: jsPDF,
  startY: number,
  groupTitle: string,
  cards: {
    label: string;
    value: string;
    helper: string;
    color: [number, number, number];
  }[],
): number {
  let y = ensureSpace(pdf, startY, 28);

  // Group header matching in-system uppercase title with dot icon
  pdf.setFillColor(...BRAND_GREEN);
  pdf.circle(MARGIN + 1.2, y + 1.2, 1.2, "F");

  pdf.setFont("helvetica", "bold");
  pdf.setFontSize(8);
  pdf.setTextColor(...TEXT_PRIMARY);
  pdf.text(groupTitle.toUpperCase(), MARGIN + 4.5, y + 2.4);

  y += 5.5;

  const gap = 3;
  const cWidth = contentWidth(pdf);
  const cardW = (cWidth - gap * (cards.length - 1)) / cards.length;
  const cardH = 17;

  cards.forEach((card, index) => {
    const x = MARGIN + index * (cardW + gap);
    // Card container matching in-system StatCard
    pdf.setFillColor(...BG_SURFACE);
    pdf.setDrawColor(...BORDER_COLOR);
    pdf.setLineWidth(0.25);
    pdf.roundedRect(x, y, cardW, cardH, 1.5, 1.5, "FD");

    // Label: uppercase tracking-wide text-text-muted
    pdf.setFont("helvetica", "bold");
    pdf.setFontSize(6.8);
    pdf.setTextColor(...TEXT_MUTED);
    pdf.text(fitText(pdf, card.label.toUpperCase(), cardW - 5), x + 3, y + 4.8);

    // Value: bold leading text, shrunk rather than truncated.
    drawFittedText(
      pdf,
      card.value,
      x + 3,
      y + 10.5,
      cardW - 5,
      10.5,
      7,
      "bold",
      card.color,
    );

    // Helper: subtext text-text-muted
    pdf.setFont("helvetica", "normal");
    pdf.setFontSize(6.8);
    pdf.setTextColor(...TEXT_MUTED);
    pdf.text(fitText(pdf, card.helper, cardW - 5), x + 3, y + 14.8);
  });

  return y + cardH + 5;
}

function drawCardTable(
  pdf: jsPDF,
  startY: number,
  title: string,
  summaryRight: { text: string; color: [number, number, number] } | undefined,
  columns: PdfColumn[],
  rows: RowCell[][],
  emptyMessage: string,
): number {
  let y = ensureSpace(pdf, startY, rows.length > 0 ? 32 : 26);

  // 1. Card Header Bar matching in-system card header
  const cWidth = contentWidth(pdf);
  pdf.setFillColor(...BG_CARD_HEADER);
  pdf.setDrawColor(...BORDER_COLOR);
  pdf.setLineWidth(0.25);
  pdf.roundedRect(MARGIN, y, cWidth, 7.5, 1.5, 1.5, "FD");

  // Title on left
  pdf.setFont("helvetica", "bold");
  pdf.setFontSize(8.5);
  pdf.setTextColor(...TEXT_PRIMARY);
  pdf.text(title.toUpperCase(), MARGIN + 4, y + 5);

  // Summary on right (e.g. Total Amount: Rs. 45,000)
  if (summaryRight) {
    pdf.setFont("helvetica", "bold");
    pdf.setFontSize(8);
    pdf.setTextColor(...summaryRight.color);
    pdf.text(summaryRight.text, MARGIN + cWidth - 4, y + 5, { align: "right" });
  }

  y += 7.5;

  if (rows.length === 0) {
    pdf.setFillColor(...BG_SURFACE);
    pdf.rect(MARGIN, y, cWidth, 12, "F");
    pdf.setDrawColor(...BORDER_COLOR);
    pdf.line(MARGIN, y + 12, MARGIN + cWidth, y + 12);
    pdf.line(MARGIN, y, MARGIN, y + 12);
    pdf.line(MARGIN + cWidth, y, MARGIN + cWidth, y + 12);

    pdf.setFont("helvetica", "normal");
    pdf.setFontSize(8.5);
    pdf.setTextColor(...TEXT_MUTED);
    pdf.text(emptyMessage, MARGIN + 4, y + 7.5);
    return y + 17;
  }

  // 2. Table Header Bar matching in-system thead
  y = drawTableHeader(pdf, y, columns);

  // 3. Rows
  rows.forEach((cells, rowIndex) => {
    if (y + ROW_HEIGHT > pdf.internal.pageSize.getHeight() - BOTTOM_MARGIN) {
      y = addContinuationPage(pdf);
      // Re-draw Card Header & Table Header on continuation page
      pdf.setFillColor(...BG_CARD_HEADER);
      pdf.setDrawColor(...BORDER_COLOR);
      pdf.setLineWidth(0.25);
      pdf.roundedRect(MARGIN, y, cWidth, 7, 1.5, 1.5, "FD");
      pdf.setFont("helvetica", "bold");
      pdf.setFontSize(8.5);
      pdf.setTextColor(...TEXT_PRIMARY);
      pdf.text(`${title.toUpperCase()} (CONTINUED)`, MARGIN + 4, y + 4.8);
      y += 7;
      y = drawTableHeader(pdf, y, columns);
    }
    y = drawTableRow(pdf, y, columns, cells, rowIndex % 2 === 1);
  });

  return y + 7;
}

function drawTableHeader(pdf: jsPDF, y: number, columns: PdfColumn[]): number {
  const cWidth = contentWidth(pdf);
  pdf.setFillColor(...BG_TABLE_HEADER);
  pdf.rect(MARGIN, y, cWidth, 6.5, "F");
  pdf.setDrawColor(...BORDER_COLOR);
  pdf.setLineWidth(0.25);
  pdf.line(MARGIN, y, MARGIN + cWidth, y);
  pdf.line(MARGIN, y + 6.5, MARGIN + cWidth, y + 6.5);
  pdf.line(MARGIN, y, MARGIN, y + 6.5);
  pdf.line(MARGIN + cWidth, y, MARGIN + cWidth, y + 6.5);

  pdf.setFont("helvetica", "bold");
  pdf.setFontSize(7.2);
  pdf.setTextColor(75, 85, 99); // #4b5563 (text-text-muted)

  let x = MARGIN;
  columns.forEach((column) => {
    const textX =
      column.align === "right"
        ? x + column.width - 3
        : column.align === "center"
          ? x + column.width / 2
          : x + 3;
    pdf.text(column.header.toUpperCase(), textX, y + 4.5, { align: column.align || "left" });
    x += column.width;
  });
  return y + 6.5;
}

function drawTableRow(
  pdf: jsPDF,
  y: number,
  columns: PdfColumn[],
  cells: RowCell[],
  shaded: boolean,
): number {
  const cWidth = contentWidth(pdf);
  pdf.setFillColor(...(shaded ? BG_ROW_ALT : BG_SURFACE));
  pdf.rect(MARGIN, y, cWidth, ROW_HEIGHT, "F");

  // Side borders
  pdf.setDrawColor(...BORDER_COLOR);
  pdf.setLineWidth(0.2);
  pdf.line(MARGIN, y, MARGIN, y + ROW_HEIGHT);
  pdf.line(MARGIN + cWidth, y, MARGIN + cWidth, y + ROW_HEIGHT);

  let x = MARGIN;
  columns.forEach((column, index) => {
    const cell = cells[index];
    const textVal = typeof cell === "object" ? cell.text : String(cell ?? "-");
    const isBadge = typeof cell === "object" && cell.badge;

    if (isBadge && cell.badge) {
      drawBadge(pdf, textVal, x, y + 4.2, cell.badge, column.width);
    } else {
      const isBold = typeof cell === "object" && cell.bold;
      const cellColor = (typeof cell === "object" && cell.color) || TEXT_PRIMARY;
      pdf.setFont("helvetica", isBold ? "bold" : "normal");
      pdf.setFontSize(7.6);
      pdf.setTextColor(...cellColor);

      const textX =
        column.align === "right"
          ? x + column.width - 3
          : column.align === "center"
            ? x + column.width / 2
            : x + 3;
      const available = column.width - 5;
      const isMonetary = /^Rs\.\s-?[\d,]+(?:\.\d+)?$/.test(textVal.trim());
      if (isMonetary) {
        let size = 7.6;
        pdf.setFontSize(size);
        while (size > 5.5 && pdf.getTextWidth(textVal) > available) {
          size = Math.max(5.5, Number((size - 0.2).toFixed(1)));
          pdf.setFontSize(size);
        }
        pdf.text(fitText(pdf, textVal, available), textX, y + 4.4, {
          align: column.align || "left",
        });
      } else {
        pdf.text(fitText(pdf, textVal, available), textX, y + 4.4, {
          align: column.align || "left",
        });
      }
    }
    x += column.width;
  });

  // Row bottom border
  pdf.setDrawColor(...BORDER_LIGHT);
  pdf.setLineWidth(0.15);
  pdf.line(MARGIN, y + ROW_HEIGHT, MARGIN + cWidth, y + ROW_HEIGHT);

  return y + ROW_HEIGHT;
}

function drawBadge(
  pdf: jsPDF,
  text: string,
  colX: number,
  y: number,
  variant: "active" | "danger" | "warning" | "info" | "neutral",
  colWidth: number,
): void {
  let bg: [number, number, number];
  let textCol: [number, number, number];
  let borderCol: [number, number, number];

  switch (variant) {
    case "active":
      bg = [236, 253, 245]; // emerald-50
      borderCol = [167, 243, 208]; // emerald-200
      textCol = [4, 120, 87]; // emerald-700
      break;
    case "danger":
      bg = [254, 242, 242]; // red-50
      borderCol = [254, 202, 202]; // red-200
      textCol = [185, 28, 28]; // red-700
      break;
    case "warning":
      bg = [254, 243, 199]; // amber-50
      borderCol = [253, 230, 138]; // amber-200
      textCol = [180, 83, 9]; // amber-700
      break;
    case "info":
      bg = [239, 246, 255]; // blue-50
      borderCol = [191, 219, 254]; // blue-200
      textCol = [29, 78, 216]; // blue-700
      break;
    default:
      bg = [243, 244, 246]; // gray-100
      borderCol = [229, 231, 235]; // gray-200
      textCol = [55, 65, 81]; // gray-700
  }

  pdf.setFont("helvetica", "bold");
  pdf.setFontSize(6.8);
  const formattedText = text.trim();
  const rawW = pdf.getTextWidth(formattedText) + 3.5;
  const badgeW = Math.min(rawW, colWidth - 2);
  const badgeH = 4.2;
  const badgeX = colX + (colWidth - badgeW) / 2;

  pdf.setFillColor(...bg);
  pdf.setDrawColor(...borderCol);
  pdf.setLineWidth(0.18);
  pdf.roundedRect(badgeX, y - 3, badgeW, badgeH, 1, 1, "FD");

  pdf.setTextColor(...textCol);
  pdf.text(fitText(pdf, formattedText, badgeW - 1), badgeX + badgeW / 2, y, {
    align: "center",
  });
}

function ensureSpace(pdf: jsPDF, y: number, neededHeight: number): number {
  return y + neededHeight > pdf.internal.pageSize.getHeight() - BOTTOM_MARGIN
    ? addContinuationPage(pdf)
    : y;
}

function addContinuationPage(pdf: jsPDF): number {
  pdf.addPage();
  const pageWidth = pdf.internal.pageSize.getWidth();
  pdf.setFillColor(...BRAND_GREEN);
  pdf.rect(0, 0, pageWidth, 2, "F");

  pdf.setFont("helvetica", "bold");
  pdf.setFontSize(8.5);
  pdf.setTextColor(...TEXT_PRIMARY);
  pdf.text("REPORTS", MARGIN, 11);

  pdf.setDrawColor(...BORDER_COLOR);
  pdf.setLineWidth(0.25);
  pdf.line(MARGIN, 14, pageWidth - MARGIN, 14);
  return 19;
}

function addPageFooters(pdf: jsPDF, gymName?: string): void {
  const pageCount = pdf.getNumberOfPages();
  const pageWidth = pdf.internal.pageSize.getWidth();
  const pageHeight = pdf.internal.pageSize.getHeight();

  for (let page = 1; page <= pageCount; page += 1) {
    pdf.setPage(page);
    pdf.setDrawColor(...BORDER_COLOR);
    pdf.setLineWidth(0.2);
    pdf.line(MARGIN, pageHeight - 11, pageWidth - MARGIN, pageHeight - 11);
    pdf.setFont("helvetica", "normal");
    pdf.setFontSize(7.5);
    pdf.setTextColor(...TEXT_MUTED);
    const pageLabel = `Page ${page} of ${pageCount}`;
    const pageLabelWidth = pdf.getTextWidth(pageLabel);
    pdf.text(
      fitText(pdf, gymName || "Gym POS", pageWidth - MARGIN * 2 - pageLabelWidth - 4),
      MARGIN,
      pageHeight - 6.5,
    );
    pdf.text(pageLabel, pageWidth - MARGIN, pageHeight - 6.5, {
      align: "right",
    });
  }
}

function contentWidth(pdf: jsPDF): number {
  return pdf.internal.pageSize.getWidth() - MARGIN * 2;
}

function drawFittedText(
  pdf: jsPDF,
  value: string,
  x: number,
  y: number,
  maxWidth: number,
  startSize: number,
  minSize: number,
  style: "normal" | "bold" | "italic" | "bolditalic",
  color: [number, number, number],
): void {
  pdf.setFont("helvetica", style);
  pdf.setTextColor(...color);
  let size = startSize;
  pdf.setFontSize(size);
  while (size > minSize && pdf.getTextWidth(value) > maxWidth) {
    size = Math.max(minSize, size - 0.5);
    pdf.setFontSize(size);
  }
  pdf.text(value, x, y);
}

function fitText(pdf: jsPDF, value: string, maxWidth: number): string {
  if (pdf.getTextWidth(value) <= maxWidth) return value;
  let shortened = value;
  while (shortened.length > 1 && pdf.getTextWidth(`${shortened}...`) > maxWidth) {
    shortened = shortened.slice(0, -1);
  }
  return `${shortened}...`;
}
