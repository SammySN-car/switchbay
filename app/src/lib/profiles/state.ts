import { writable } from 'svelte/store';
import type { Profile, ProfileListResult } from '../protocol/generated';
import { rpc } from '../rpc';

export const profilesById = writable<Record<string, Profile>>({});

export async function refreshProfiles() {
  try {
    const { profiles } = await rpc<ProfileListResult>('profile.list');
    profilesById.set(Object.fromEntries(profiles.map((profile) => [profile.profileId, profile])));
  } catch {
    // Session views can render before the daemon is available.
  }
}
