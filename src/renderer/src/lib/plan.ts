/** Free plan limit in GB: set RENDERER_VITE_FREE_LIMIT_GB in .env (default 20). */
const FREE_LIMIT_GB = Number(import.meta.env.RENDERER_VITE_FREE_LIMIT_GB) || 20

/** How much data the Free plan can recover in total. */
export const FREE_RECOVERY_LIMIT_BYTES = FREE_LIMIT_GB * 1000 ** 3

/** Bangladeshi Taka, e.g. ৳1,999 */
export function formatTaka(amount: number): string {
  return `৳${amount.toLocaleString('en-IN')}`
}
