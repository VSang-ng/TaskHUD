import type { ReactNode } from 'react';

export interface KbdProps {
  children: ReactNode;
  highlight?: boolean;
  className?: string;
}

export function Kbd({ children, highlight = false, className = '' }: KbdProps) {
  return (
    <kbd
      className={`inline-flex select-none items-center justify-center rounded-[3px] border px-[4.5px] py-[1px] font-mono text-[9.5px] leading-[1.3] ${
        highlight
          ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[var(--amber-light)]'
          : 'border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] text-[#94a3b8]'
      } ${className}`}
    >
      {children}
    </kbd>
  );
}
