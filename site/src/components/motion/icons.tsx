// Icons from lucide (ISC, listed in THIRD_PARTY_NOTICES), the set the app itself uses.
import type { ReactNode } from "react";

function Lucide({ children, className }: { children: ReactNode; className?: string | undefined }) {
  return (
    <svg className={className} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
      {children}
    </svg>
  );
}

type IconProps = { className?: string | undefined };

export const Gauge = (p: IconProps) => (
  <Lucide {...p}>
    <path d="m12 14 4-4" />
    <path d="M3.34 19a10 10 0 1 1 17.32 0" />
  </Lucide>
);
export const LoaderCircle = (p: IconProps) => (
  <Lucide {...p}>
    <path d="M21 12a9 9 0 1 1-6.219-8.56" />
  </Lucide>
);
export const ChevronRight = (p: IconProps) => (
  <Lucide {...p}>
    <path d="m9 18 6-6-6-6" />
  </Lucide>
);
export const ChevronDown = (p: IconProps) => (
  <Lucide {...p}>
    <path d="m6 9 6 6 6-6" />
  </Lucide>
);
export const ArrowUp = (p: IconProps) => (
  <Lucide {...p}>
    <path d="m5 12 7-7 7 7" />
    <path d="M12 19V5" />
  </Lucide>
);
export const Plus = (p: IconProps) => (
  <Lucide {...p}>
    <path d="M5 12h14" />
    <path d="M12 5v14" />
  </Lucide>
);
export const Square = (p: IconProps) => (
  <Lucide {...p}>
    <rect width="18" height="18" x="3" y="3" rx="2" />
  </Lucide>
);
