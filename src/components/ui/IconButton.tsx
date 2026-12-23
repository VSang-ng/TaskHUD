import { forwardRef } from 'react';
import type { ButtonHTMLAttributes } from 'react';

export type IconButtonVariant = 'ghost' | 'amber' | 'danger' | 'subtle';
export type IconButtonSize = 'xs' | 'sm' | 'md';

export interface IconButtonProps
  extends ButtonHTMLAttributes<HTMLButtonElement> {
  label: string;
  active?: boolean;
  variant?: IconButtonVariant;
  size?: IconButtonSize;
}

const SIZE_CLASSES: Record<IconButtonSize, string> = {
  xs: 'h-5 w-5 rounded-[4px]',
  sm: 'h-6 w-6 rounded-[5px]',
  md: 'h-7 w-7 rounded-[6px]',
};

function getVariantClasses(variant: IconButtonVariant, active: boolean): string {
  if (active) {
    return 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[var(--amber)]';
  }

  switch (variant) {
    case 'amber':
      return 'border-[rgba(245,158,11,0.38)] bg-[rgba(245,158,11,0.10)] text-[var(--amber)] hover:bg-[rgba(245,158,11,0.22)] hover:border-[rgba(245,158,11,0.52)]';
    case 'danger':
      return 'border-transparent bg-transparent text-[var(--text-secondary)] hover:bg-[rgba(252,165,165,0.12)] hover:text-[var(--danger)]';
    case 'subtle':
      return 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.03)] text-[var(--text-secondary)] hover:bg-[rgba(255,255,255,0.08)] hover:text-[var(--text-primary)]';
    case 'ghost':
    default:
      return 'border-transparent bg-transparent text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]';
  }
}

export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(
  function IconButton(
    {
      label,
      active = false,
      variant = 'ghost',
      size = 'sm',
      type = 'button',
      title,
      className = '',
      disabled,
      children,
      ...rest
    },
    ref,
  ) {
    return (
      <button
        ref={ref}
        type={type}
        aria-label={label}
        title={title ?? label}
        disabled={disabled}
        className={`inline-flex shrink-0 cursor-pointer items-center justify-center border transition-colors duration-120 disabled:cursor-not-allowed disabled:opacity-40 ${
          SIZE_CLASSES[size]
        } ${getVariantClasses(variant, active)} ${className}`}
        {...rest}
      >
        {children}
      </button>
    );
  },
);
