/** Shared display helpers: relative dates and status → badge classes. */

/** Compact relative date for table cells; falls back to the locale date. */
export function shortDate(iso: string): string {
  const time = new Date(iso).getTime();
  if (!Number.isFinite(time)) return String(iso);
  const mins = Math.round((Date.now() - time) / 60000);
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins} min ago`;
  if (mins < 1440) return `${Math.round(mins / 60)} h ago`;
  return new Date(iso).toLocaleDateString();
}

/** Visual class for run/session statuses on tables and lists. */
export function statusBadge(status: string): string {
  if (status === "completed") return "badge badge-success";
  if (status === "failed") return "badge badge-danger";
  if (status === "running") return "badge badge-primary";
  return "badge badge-neutral";
}

/** Curation item status badge classes (training-data workflow). */
export function itemStatusBadge(status: string): string {
  if (status === "approved") return "badge badge-success";
  if (status === "rejected") return "badge badge-danger";
  return "badge badge-neutral";
}

/** Chart series palette — mirrors the --color-chart-1…5 token scale. */
export const SERIES_COLORS = [
  "var(--color-chart-1)",
  "var(--color-chart-2)",
  "var(--color-chart-3)",
  "var(--color-chart-4)",
  "var(--color-chart-5)",
];
