import { apiDelete, apiPost } from '@/lib/api/httpClient';

export interface SessionIdentity {
  user_id: string;
  team_id: string;
  expires_at: string;
}

export function login(userId: string, password: string) {
  return apiPost<SessionIdentity>('/session', {
    user_id: userId,
    password,
  });
}

export function logout() {
  return apiDelete<unknown>('/session');
}
