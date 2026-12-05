import { invokeCommand } from "../tauri";

export interface GymSettings {
  gym_name: string;
  gym_tagline: string | null;
  gym_logo: string | null;
  gym_address: string | null;
  gym_phone: string | null;
  gym_email: string | null;
  gym_website: string | null;
}

export interface ReceiptSettings {
  receipt_title: string;
  receipt_footer: string | null;
  show_phone: boolean;
  show_address: boolean;
  show_member_id: boolean;
  show_notes: boolean;
}

export interface PrintSettings {
  destination: "print_window" | "pdf" | "thermal";
  paper_width: "58" | "80";
  font_size: number;
  thermal_printer_name: string | null;
  thermal_characters_per_line: number | null;
  show_gym_name: boolean;
  show_gym_logo: boolean;
  show_gym_tagline: boolean;
  show_gym_phone: boolean;
  show_gym_address: boolean;
  show_receipt_title: boolean;
  show_receipt_number: boolean;
  show_date: boolean;
  show_member_info: boolean;
  show_plan_info: boolean;
  show_period: boolean;
  show_payment_month: boolean;
  show_amount_received: boolean;
  show_method: boolean;
  show_received_by: boolean;
  show_remaining_balance: boolean;
  show_notes: boolean;
  show_footer: boolean;
}

export interface BackupSettings {
  directory: string | null;
  daily_enabled: boolean;
  close_enabled: boolean;
  last_backup_at: string | null;
  keep_count: number;
}

export interface BillingSettings {
  timing: "prepaid" | "postpaid";
}

export interface AllSettings {
  gym: GymSettings;
  receipt: ReceiptSettings;
  print: PrintSettings;
  backup: BackupSettings;
  billing: BillingSettings;
}

export interface MemberFormSettings {
  visible_fields: string[];
}

export interface PaymentFormSettings {
  visible_fields: string[];
}

export async function getAllSettings(): Promise<AllSettings> {
  return invokeCommand<AllSettings>("get_all_settings");
}

export async function getMemberFormSettings(): Promise<MemberFormSettings> {
  return invokeCommand<MemberFormSettings>("get_member_form_settings");
}

export async function saveMemberFormSettings(
  settings: MemberFormSettings,
): Promise<void> {
  return invokeCommand<void>("save_member_form_settings", { settings });
}

export async function getPaymentFormSettings(): Promise<PaymentFormSettings> {
  return invokeCommand<PaymentFormSettings>("get_payment_form_settings");
}

export async function savePaymentFormSettings(
  settings: PaymentFormSettings,
): Promise<void> {
  return invokeCommand<void>("save_payment_form_settings", { settings });
}

export async function saveGymSettings(gym: GymSettings): Promise<void> {
  return invokeCommand<void>("save_gym_settings", { gym });
}

export async function saveReceiptSettings(receipt: ReceiptSettings): Promise<void> {
  return invokeCommand<void>("save_receipt_settings", { receipt });
}

export async function savePrintSettings(print: PrintSettings): Promise<void> {
  return invokeCommand<void>("save_print_settings", { print });
}

export async function saveBackupSettings(backup: BackupSettings): Promise<void> {
  return invokeCommand<void>("save_backup_settings", { backup });
}

export async function getBillingSettings(): Promise<BillingSettings> {
  return invokeCommand<BillingSettings>("get_billing_settings");
}

export async function saveBillingSettings(settings: BillingSettings): Promise<void> {
  return invokeCommand<void>("save_billing_settings", { settings });
}

export async function selectBackupFolder(): Promise<string | null> {
  return invokeCommand<string | null>("select_backup_folder");
}

export async function selectGymLogo(): Promise<string | null> {
  return invokeCommand<string | null>("select_gym_logo");
}

export async function backupDatabase(directory: string): Promise<string> {
  return invokeCommand<string>("backup_database", { directory });
}

export async function selectBackupFile(): Promise<string | null> {
  return invokeCommand<string | null>("select_backup_file");
}

export interface RestoreBackupResult {
  source: string;
  /** Copy of the data that was replaced, kept so the restore can be undone. */
  safetyBackup: string;
}

export async function restoreBackup(
  source: string,
  adminPassword: string,
): Promise<RestoreBackupResult> {
  return invokeCommand<RestoreBackupResult>("restore_backup", { source, adminPassword });
}

export interface WhatsAppSettings {
  default_country_code: string;
  launch_mode: "web" | "desktop";
  member_dues_template: string;
  supplier_dues_template: string;
}

export async function getWhatsAppSettings(): Promise<WhatsAppSettings> {
  return invokeCommand<WhatsAppSettings>("get_whatsapp_settings");
}

export async function saveWhatsAppSettings(
  settings: WhatsAppSettings,
): Promise<void> {
  return invokeCommand<void>("save_whatsapp_settings", { settings });
}

export async function openWhatsAppUrl(url: string): Promise<void> {
  return invokeCommand<void>("open_whatsapp_url", { url });
}

