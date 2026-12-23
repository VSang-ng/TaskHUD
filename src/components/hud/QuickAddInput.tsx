import { FileText, Plus } from 'lucide-react';
import { type KeyboardEvent, useRef, useState } from 'react';
import { HUD_LIMITS } from '../../lib/constants';

export interface QuickAddInputProps {
  disabled?: boolean;
  onAdd: (title: string, description?: string) => Promise<void> | void;
}

export function QuickAddInput({ disabled = false, onAdd }: QuickAddInputProps) {
  const [title, setTitle] = useState('');
  const [description, setDescription] = useState('');
  const [showDescription, setShowDescription] = useState(false);
  const [isSubmitting, setIsSubmitting] = useState(false);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const descRef = useRef<HTMLTextAreaElement | null>(null);
  const submittingRef = useRef(false);

  const submit = async () => {
    if (disabled || submittingRef.current) return;

    const trimmedTitle = title.trim();
    if (
      trimmedTitle.length === 0 ||
      trimmedTitle.length > HUD_LIMITS.TASK_TITLE_MAX
    ) {
      return;
    }

    const trimmedDesc = description.trim();
    const descToSend = trimmedDesc.length > 0 ? description : undefined;
    const prevDesc = description;
    const prevShowDesc = showDescription;

    submittingRef.current = true;
    setIsSubmitting(true);
    setTitle('');
    setDescription('');
    setShowDescription(false);

    try {
      await onAdd(trimmedTitle, descToSend);
    } catch {
      // Restore draft so user does not lose typed text on failure
      setTitle(trimmedTitle);
      setDescription(prevDesc);
      setShowDescription(prevShowDesc);
    } finally {
      submittingRef.current = false;
      setIsSubmitting(false);
      requestAnimationFrame(() => {
        inputRef.current?.focus();
      });
    }
  };

  const handleTitleKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      void submit();
    } else if (e.key === 'Escape') {
      if (title.length > 0) {
        e.preventDefault();
        setTitle('');
      } else if (showDescription && description.length === 0) {
        e.preventDefault();
        setShowDescription(false);
      }
    }
  };

  const handleDescriptionKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      void submit();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      if (description.length === 0) {
        setShowDescription(false);
      }
      inputRef.current?.focus();
    }
  };

  const toggleDescription = () => {
    setShowDescription((prev) => {
      const next = !prev;
      if (next) {
        requestAnimationFrame(() => {
          descRef.current?.focus();
        });
      }
      return next;
    });
  };

  const showLimitCounter = title.length >= 200;
  const hasDescriptionDraft = description.trim().length > 0;

  return (
    <div
      className={`flex flex-col gap-1.5 rounded-[6px] border border-dashed bg-[var(--surface-context)] px-[9px] py-[6.5px] transition-colors ${
        disabled
          ? 'border-[rgba(255,255,255,0.08)] opacity-55'
          : 'border-[rgba(255,255,255,0.14)] focus-within:border-[var(--amber-border)]'
      }`}
    >
      <div className="flex items-center gap-[7px]">
        <Plus
          className="h-[13px] w-[13px] shrink-0 text-[var(--text-muted)]"
          strokeWidth={2}
          aria-hidden="true"
        />

        <input
          ref={inputRef}
          type="text"
          value={title}
          disabled={disabled || isSubmitting}
          maxLength={HUD_LIMITS.TASK_TITLE_MAX}
          onChange={(e) => setTitle(e.target.value)}
          onKeyDown={handleTitleKeyDown}
          placeholder="Add a new task... (Enter)"
          aria-label="Add a new task"
          className="min-w-0 flex-1 border-none bg-transparent text-[12px] text-[var(--text-primary)] outline-none placeholder:text-[var(--text-muted)] disabled:cursor-not-allowed"
        />

        {showLimitCounter ? (
          <span className="hud-tabular shrink-0 font-mono text-[9.5px] text-[var(--text-muted)]">
            {title.length}/{HUD_LIMITS.TASK_TITLE_MAX}
          </span>
        ) : null}

        <button
          type="button"
          disabled={disabled || isSubmitting}
          onClick={toggleDescription}
          aria-expanded={showDescription}
          aria-label={
            showDescription
              ? 'Hide optional task description'
              : 'Add optional task description'
          }
          title={
            showDescription
              ? 'Hide description box'
              : 'Add optional description'
          }
          className={`inline-flex h-[19px] w-[19px] shrink-0 cursor-pointer items-center justify-center rounded-[4px] border transition-colors disabled:cursor-not-allowed disabled:opacity-40 ${
            showDescription || hasDescriptionDraft
              ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[#fbbf24]'
              : 'border-transparent text-[var(--text-muted)] hover:bg-[rgba(255,255,255,0.07)] hover:text-[var(--text-secondary)]'
          }`}
        >
          <FileText className="h-[11px] w-[11px]" aria-hidden="true" />
        </button>

        <kbd
          className="inline-block shrink-0 rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[4.5px] py-[1px] font-mono text-[9.5px] leading-[1.3] text-[#94a3b8]"
          aria-hidden="true"
        >
          ↵
        </kbd>
      </div>

      {showDescription ? (
        <div className="border-t border-[rgba(255,255,255,0.06)] pt-1.5 pl-5">
          <textarea
            ref={descRef}
            rows={2}
            value={description}
            disabled={disabled || isSubmitting}
            maxLength={HUD_LIMITS.TASK_DESCRIPTION_MAX}
            onChange={(e) => setDescription(e.target.value)}
            onKeyDown={handleDescriptionKeyDown}
            placeholder="Optional description, specs, or notes... (Ctrl+Enter to add)"
            aria-label="Optional task description"
            className="w-full resize-none border-none bg-transparent font-mono text-[11px] leading-[1.45] text-[#cbd5e1] outline-none placeholder:text-[var(--text-muted)] disabled:cursor-not-allowed"
          />
        </div>
      ) : null}
    </div>
  );
}
