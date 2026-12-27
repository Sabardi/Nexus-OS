import { createContext, useContext } from 'react';
import type { Permission, User } from './types';

export interface SessionInfo {
  user: User;
  version: string;
  can: (permission: Permission) => boolean;
  reload: () => Promise<void>;
}
export const SessionContext = createContext<SessionInfo | null>(null);

export function useSession(): SessionInfo {
  const session = useContext(SessionContext);
  if (!session) throw new Error('not signed in');
  return session;
}
