import { History, Plus, RefreshCw, X } from 'lucide-react';
import { type FormEvent, useState } from 'react';
import { useEscapeLayer } from '../../hooks/useEscapeLayer';
import { HUD_LIMITS } from '../../lib/constants';
import type { ActivityLogDto, ProjectSummaryDto } from '../../types/hud';
import { IconButton } from '../ui/IconButton';

export interface ActivityLogDrawerProps {
  open: boolean;
  project: ProjectSummaryDto | null;
  logs: ActivityLogDto[];
  loading: boolean;
  onClose: () => void;
  onRefresh?: () => void;
  onLogNote?: (summary: string) => Promise<ActivityLogDto | null> | void;
}

function formatRelativeTime(timestampMs: number, nowMs: number = Date.now()): string {
  if (!Number.isFinite(timestampMs) || timestampMs <= 0) {
    return '--';
  }
  const diffSec = Math.floor((nowMs - timestampMs) / 1000);
  if (diffSec < 60) {
    return 'just now';
  }
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) {
    return `${diffMin}m ago`;
  }
  const diffHour = Math.floor(diffMin / 60);
  if (diffHour < 24) {
    return `${diffHour}h ago`;
  }
  const diffDay = Math.floor(diffHour / 24);
  if (diffDay < 7) {
    return `${diffDay}d ago`;
  }
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) {
    return '--';
  }
  return date.toLocaleString('en-US', {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}

function formatEventTypeLabel(eventType: string): string {
  switch (eventType) {
    case 'parent_auto_completed':
      return 'auto-done';
    case 'task_broken_down':
      return 'breakdown';
    default:
      return eventType.replace(/_/g, ' ');
  }
}

function sourceBadgeClass(source: string): string {
  const lower = source.toLowerCase();
  if (lower === 'hud') {
    return 'border-[rgba(245,158,11,0.28)] bg-[var(--amber-dim)] text-[#fbbf24]';
  }
  if (lower === 'mcp' || lower.includes('claude') || lower.includes('codex') || lower.includes('antigravity')) {
    return 'border-[rgba(56,189,248,0.28)] bg-[rgba(56,189,248,0.12)] text-[#7dd3fc]';
  }
  if (lower === 'cli') {
    return 'border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.12)] text-[#6ee7b7]';
  }
  return 'border-[rgba(255,255,255,0.10)] bg-[rgba(255,255,255,0.05)] text-[var(--text-secondary)]';
}

export function ActivityLogDrawer({
  open,
  project,
  logs,
  loading,
  onClose,
  onRefresh,
  onLogNote,
}: ActivityLogDrawerProps) {
  const [noteDraft, setNoteDraft] = useState('');
  const [submitting, setSubmitting] = useState(false);

  useEscapeLayer(open, onClose);

  if (!open || !project) {
    return null;
  }

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!onLogNote || submitting) {
      return;
    }
    const trimmed = noteDraft.trim();
    if (!trimmed) {
      return;
    }
    setSubmitting(true);
    try {
      const result = await onLogNote(trimmed);
      if (result !== null) {
        setNoteDraft('');
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <section
      role="region"
      aria-label="Project Activity Log"
      className="mx-3 mb-2 flex shrink-0 flex-col overflow-hidden rounded-[7px] border border-[var(--hud-border-strong)] bg-[var(--surface-context-solid)]"
    >
      <div className="flex items-center justify-between gap-2 border-b border-[var(--hud-border-subtle)] px-2.5 py-1.5">
        <span className="inline-flex min-w-0 items-center gap-1.5 text-[10.5px] font-semibold uppercase tracking-[0.06em] text-[var(--text-secondary)]">
          <History className="h-3 w-3 shrink-0 text-[var(--amber)]" aria-hidden="true" />
          <span className="truncate">Activity Log</span>
          {logs.length > 0 ? (
            <span className="hud-tabular font-mono text-[9.5px] font-normal text-[var(--text-muted)]">
              ({logs.length})
            </span>
          ) : null}
        </span>

        <div className="flex shrink-0 items-center gap-0.5">
          {onRefresh ? (
            <IconButton
              size="xs"
              label="Refresh activity log"
              onClick={onRefresh}
            >
              <RefreshCw
                className={`h-2.5 w-2.5 ${loading ? 'animate-spin' : ''}`}
              />
            </IconButton>
          ) : null}
          <IconButton
            size="xs"
            label="Close activity log"
            onClick={onClose}
          >
            <X className="h-3 w-3" />
          </IconButton>
        </div>
      </div>

      {onLogNote ? (
        <form
          onSubmit={(e) => {
            void handleSubmit(e);
          }}
          className="flex items-center gap-1.5 border-b border-[var(--hud-border-subtle)] px-2 py-1.5"
        >
          <input
            type="text"
            value={noteDraft}
            maxLength={HUD_LIMITS.ACTIVITY_SUMMARY_MAX}
            onChange={(e) => setNoteDraft(e.target.value)}
            placeholder="Log a quick note..."
            aria-label="Log activity note"
            disabled={submitting}
            className="min-w-0 flex-1 rounded-[4px] border border-[rgba(255,255,255,0.10)] bg-[#0f1216] px-2 py-1 text-[11px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--amber-border)] focus:outline-none disabled:opacity-60"
          />
          <button
            type="submit"
            disabled={submitting || !noteDraft.trim()}
            aria-label="Add activity note"
            title="Add note"
            className="inline-flex h-[24px] shrink-0 cursor-pointer items-center gap-1 rounded-[4px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-2 font-mono text-[10px] font-semibold text-[var(--amber-light)] transition-colors hover:bg-[rgba(245,158,11,0.24)] disabled:cursor-not-allowed disabled:opacity-45"
          >
            <Plus className="h-2.5 w-2.5" strokeWidth={2.4} aria-hidden="true" />
            <span>Log</span>
          </button>
        </form>
      ) : null}

      <div className="flex max-h-[168px] flex-col gap-1 overflow-y-auto p-1.5">
        {loading && logs.length === 0 ? (
          <div className="px-2 py-3 text-center font-mono text-[10.5px] text-[var(--text-muted)]">
            Loading activity...
          </div>
        ) : logs.length === 0 ? (
          <div className="px-2 py-3 text-center text-[11px] text-[var(--text-muted)]">
            No activity recorded yet.
          </div>
        ) : (
          logs.map((entry) => (
            <div
              key={entry.id}
              className="flex flex-col gap-0.5 rounded-[5px] border border-[rgba(255,255,255,0.05)] bg-[rgba(255,255,255,0.02)] px-2 py-1.5"
            >
              <div className="flex items-center justify-between gap-1.5">
                <div className="flex min-w-0 items-center gap-1">
                  <span
                    className={`shrink-0 rounded-[3.5px] border px-1 py-[0.5px] font-mono text-[9px] font-medium ${sourceBadgeClass(entry.source)}`}
                  >
                    {entry.source}
                  </span>
                  <span className="truncate font-mono text-[9px] text-[var(--text-muted)]">
                    {formatEventTypeLabel(entry.eventType)}
                  </span>
                </div>
                <span className="hud-tabular shrink-0 font-mono text-[9px] text-[var(--text-muted)]">
                  {formatRelativeTime(entry.createdAt)}
                </span>
              </div>
              <p className="break-words text-[11px] leading-[1.38] text-[#cbd5e1]">
                {entry.summary}
              </p>
            </div>
          ))
        )}
      </div>
    </section>
  );
}
