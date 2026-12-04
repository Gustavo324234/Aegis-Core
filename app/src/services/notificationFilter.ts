export interface FilterableNotification {
  package_name: string;
  title: string;
  body: string;
}

const OTP_CODE_REGEX = /\b\d{4,8}\b/;
const OTP_KEYWORDS = [
  'código',
  'codigo',
  'code',
  'otp',
  'token',
  'clave',
  'verificación',
  'verificacion',
  '2fa',
  'no compartas',
  'do not share',
  'pin de seguridad',
];

/**
 * Local anti-OTP / 2FA filter executed strictly on-device before any network call.
 */
export function isOtpOrSensitive2FA(title: string, body: string): boolean {
  const combined = `${title} ${body}`.toLowerCase();
  if (!OTP_CODE_REGEX.test(combined)) {
    return false;
  }
  return OTP_KEYWORDS.some((kw) => combined.includes(kw));
}

/**
 * Enforces explicit allowlist + local anti-OTP filter before forwarding to ank-server.
 * Default allowlist is empty `[]`, which forwards 0 notifications.
 */
export function shouldForwardNotification(
  item: FilterableNotification,
  allowlistPackages: string[],
): boolean {
  if (!Array.isArray(allowlistPackages) || allowlistPackages.length === 0) {
    return false;
  }
  const pkg = (item.package_name || '').trim();
  if (!pkg || pkg.startsWith('com.aegis') || pkg.startsWith('io.aegis')) {
    return false;
  }
  if (!allowlistPackages.includes(pkg)) {
    return false;
  }
  if (isOtpOrSensitive2FA(item.title || '', item.body || '')) {
    return false;
  }
  return true;
}
