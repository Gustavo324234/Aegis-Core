// Unified OAuth Configuration — Aegis OS (via Orion ID)
// Mobile OAuth flows are initiated via `POST /api/oauth/{provider}/start`
// in `@/services/oauthService.ts` (`connectProviderUnified`), using the
// Orion ID relay bounce (`connect.orioncrea.com`) and returning to `aegis://oauth-done`.
// Tokens are exchanged and encrypted directly inside the user's Citadel enclave.

export const UNIFIED_OAUTH_RETURN_URI = 'aegis://oauth-done';

export const OAUTH_CONFIG = {
  google: {
    scopes: [
      'https://www.googleapis.com/auth/youtube.readonly',
      'https://www.googleapis.com/auth/calendar.readonly',
      'https://www.googleapis.com/auth/drive.readonly',
      'https://www.googleapis.com/auth/gmail.readonly',
      'email',
      'profile',
    ],
  },
  spotify: {
    scopes: [
      'user-read-playback-state',
      'user-modify-playback-state',
      'user-read-currently-playing',
      'streaming',
      'playlist-read-private',
    ],
  },
} as const;
