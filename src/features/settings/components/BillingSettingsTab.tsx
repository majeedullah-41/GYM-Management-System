import { useCallback, useEffect, useState } from "react";
import { Save } from "lucide-react";
import { Button } from "../../../components/ui/Button";
import { LoadingState } from "../../../components/ui/LoadingState";
import { ErrorState } from "../../../components/ui/ErrorState";
import { useToast } from "../../../components/feedback/ToastProvider";
import {
  getBillingSettings,
  saveBillingSettings,
  type BillingSettings,
} from "../../../lib/api/settings";

const OPTIONS: {
  value: BillingSettings["timing"];
  title: string;
  description: string;
}[] = [
  {
    value: "postpaid",
    title: "Postpaid (collect at period end)",
    description:
      "The current period is shown as running but is only billed once it ends. Best when members pay after using the month.",
  },
  {
    value: "prepaid",
    title: "Prepaid (collect at period start)",
    description:
      "Each period is due on its first day. The running period counts as outstanding until it is paid.",
  },
];

export function BillingSettingsTab() {
  const { addToast } = useToast();
  const [timing, setTiming] = useState<BillingSettings["timing"]>("postpaid");
  const [saved, setSaved] = useState<BillingSettings["timing"]>("postpaid");
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const load = useCallback(async () => {
    setLoaded(false);
    try {
      setError(null);
      const settings = await getBillingSettings();
      setTiming(settings.timing);
      setSaved(settings.timing);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load billing settings");
    } finally {
      setLoaded(true);
    }
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const handleSave = async () => {
    setSaving(true);
    try {
      await saveBillingSettings({ timing });
      setSaved(timing);
      addToast({ variant: "success", title: "Billing settings saved" });
    } catch (err) {
      addToast({
        variant: "error",
        title: "Error",
        message: err instanceof Error ? err.message : "Failed to save billing settings",
      });
    } finally {
      setSaving(false);
    }
  };

  if (!loaded && !error) return <LoadingState message="Loading billing settings..." />;
  if (error) return <ErrorState message={error} onRetry={load} />;

  return (
    <div className="rounded-lg border border-border bg-surface p-5">
      <h3 className="mb-1 text-base font-semibold text-text-primary">Billing Timing</h3>
      <p className="mb-4 text-sm text-text-muted">
        Choose when a membership period's fee becomes due. This changes which existing unpaid
        periods appear collectible; recorded payments and receipts are never changed.
      </p>

      <div className="max-w-2xl space-y-2">
        {OPTIONS.map((option) => {
          const active = timing === option.value;
          return (
            <label
              key={option.value}
              className={`flex cursor-pointer items-start gap-3 rounded-md border px-3 py-3 transition-colors ${
                active
                  ? "border-[#17613f] bg-secondary-bg/60"
                  : "border-border hover:bg-secondary-bg/40"
              }`}
            >
              <input
                type="radio"
                name="billing-timing"
                checked={active}
                onChange={() => setTiming(option.value)}
                className="mt-0.5 h-4 w-4 border-border text-primary focus:ring-primary"
              />
              <span className="min-w-0 flex-1">
                <span className="block text-sm font-medium text-text-primary">
                  {option.title}
                </span>
                <span className="block text-xs text-text-muted">{option.description}</span>
              </span>
            </label>
          );
        })}
      </div>

      <div className="mt-5">
        <Button
          onClick={handleSave}
          loading={saving}
          disabled={timing === saved}
          className="bg-[#17613f] hover:bg-[#104b31]"
        >
          <Save size={14} className="mr-1.5" />
          Save Changes
        </Button>
      </div>
    </div>
  );
}
