import type { Platform } from '@/lib/content';

export interface PlatformHints {
  platform?: string | undefined;
  mobile?: boolean | undefined;
  userAgent: string;
  touchPoints?: number | undefined;
}

export function detectPlatform(hints: PlatformHints): Platform {
  if (hints.mobile) return 'mobile';
  switch (hints.platform) {
    case 'Windows':
      return 'windows';
    case 'macOS':
      return 'macos';
    case 'Linux':
    case 'Chrome OS':
      return 'linux';
    case 'Android':
    case 'iOS':
      return 'mobile';
  }
  const ua = hints.userAgent;
  if (/Android|iPhone|iPad|iPod|Mobile/i.test(ua)) return 'mobile';
  if (/Windows/i.test(ua)) return 'windows';
  if (/Macintosh|Mac OS X/i.test(ua)) return (hints.touchPoints ?? 0) > 1 ? 'mobile' : 'macos';
  if (/Linux|X11|CrOS/i.test(ua)) return 'linux';
  return 'macos';
}

export function browserHints(): PlatformHints {
  const data = (navigator as Navigator & { userAgentData?: { platform?: string; mobile?: boolean } }).userAgentData;
  return {
    platform: data?.platform,
    mobile: data?.mobile,
    userAgent: navigator.userAgent,
    touchPoints: navigator.maxTouchPoints,
  };
}
