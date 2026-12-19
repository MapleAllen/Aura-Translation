import { invoke } from '@tauri-apps/api/core';

// Source builds opt in on both sides. A production bundle must not send trial IPC.
export const guestTrialEnabled = import.meta.env.MODE === 'test' || import.meta.env.VITE_AURA_GUEST_TRIAL === '1';

export function getGuestStatus() {
  if (!guestTrialEnabled) return Promise.resolve(null);
  return invoke<{ available: boolean }>('get_guest_trial_status').catch(() => null);
}
