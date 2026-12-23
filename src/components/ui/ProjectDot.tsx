export type ProjectDotSize = 'sm' | 'md' | 'lg';

export interface ProjectDotProps {
  color: string;
  size?: ProjectDotSize;
  ring?: boolean;
  className?: string;
  title?: string;
}

const SIZE_CLASSES: Record<ProjectDotSize, string> = {
  sm: 'h-[6px] w-[6px]',
  md: 'h-[7px] w-[7px]',
  lg: 'h-[10px] w-[10px]',
};

export function ProjectDot({
  color,
  size = 'md',
  ring = false,
  className = '',
  title,
}: ProjectDotProps) {
  return (
    <span
      title={title}
      aria-hidden={title ? undefined : true}
      className={`inline-block shrink-0 rounded-full ${SIZE_CLASSES[size]} ${
        ring ? 'ring-2 ring-white/80 ring-offset-1 ring-offset-[#121418]' : ''
      } ${className}`}
      style={{ backgroundColor: color }}
    />
  );
}
