import { useEffect, useState } from 'react';
import { getHost } from './api';
import { UNKNOWN_HOST, type HostInfo } from './commands';

let cached: Promise<HostInfo> | null = null;
let known: HostInfo | null = null;

/** The computer AX Admin runs on (asked once per page load). */
export function useHost(): HostInfo {
  const [host, setHost] = useState<HostInfo>(known ?? UNKNOWN_HOST);
  useEffect(() => {
    if (known) return;
    let live = true;
    cached ??= getHost().then((h) => { known = h; return h; });
    void cached.then((h) => { if (live) setHost(h); });
    return () => { live = false; };
  }, []);
  return host;
}
