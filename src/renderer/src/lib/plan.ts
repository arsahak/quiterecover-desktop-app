/** How much data the Free plan can recover in total. Change this one number to change the limit. */
export const FREE_RECOVERY_LIMIT_BYTES = 1 * 1000 ** 3 // 1 GB

/** Bangladeshi Taka, e.g. ৳1,999 */
export function formatTaka(amount: number): string {
  return `৳${amount.toLocaleString('en-IN')}`
}
