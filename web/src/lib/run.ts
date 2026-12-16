import { toast } from 'sonner'

/**
 * Awaits a backend call and shows its error, if any, as a toast. Resolves to
 * the result, or undefined if it failed. Command errors are messages written
 * for the user.
 */
export async function run<T>(promise: Promise<T>): Promise<T | undefined> {
  try {
    return await promise
  } catch (err) {
    toast.error(typeof err === 'string' ? err : err instanceof Error ? err.message : String(err))
    return undefined
  }
}
