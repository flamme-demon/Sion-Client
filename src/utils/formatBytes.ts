import i18n from "../i18n";

const UNITS = [["megabyte", 1024 * 1024], ["kilobyte", 1024], ["byte", 1]] as const;

/** Readable size in the interface language ("1.5 MB", "1,5 Mo"). */
export function formatBytes(bytes: number): string {
  const [unit, scale] = UNITS.find(([, scale]) => bytes >= scale) ?? UNITS[2];
  return new Intl.NumberFormat(i18n.language || "en", { style: "unit", unit, maximumFractionDigits: 1 })
    .format(bytes / scale);
}
