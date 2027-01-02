import { Plus, Search, Zap } from 'lucide-react';
import { type KeyboardEvent, useEffect, useMemo, useRef, useState } from 'react';
import { useEscapeLayer } from '../../hooks/useEscapeLayer';
import { HUD_LIMITS } from '../../lib/constants';
import {
  applyProjectCandidateToQuery,
  evaluateQuickCapture,
  type QuickCapturePayload,
} from '../../lib/quickCaptureParser';
import type { ProjectSummaryDto } from '../../types/hud';

export type { QuickCapturePayload } from '../../lib/quickCaptureParser';

export interface QuickSwitcherModalProps {
  open: boolean;
  projects: ProjectSummaryDto[];
  activeProjectId: string | null;
  onSelectProject: (projectId: string) => void;
  onQuickCapture: (payload: QuickCapturePayload) => Promise<void> | void;
  onClose: (restoreFocus: boolean) => void;
}

export function QuickSwitcherModal({
  open,
  projects,
  activeProjectId,
  onSelectProject,
  onQuickCapture,
  onClose,
}: QuickSwitcherModalProps) {
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [captureError, setCaptureError] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  // Reset state and auto-focus search input whenever the switcher opens.
  useEffect(() => {
    if (!open) return;
    setQuery('');
    setSelectedIndex(0);
    setIsSubmitting(false);
    setCaptureError(null);
    const frameId = requestAnimationFrame(() => {
      inputRef.current?.focus();
    });
    return () => cancelAnimationFrame(frameId);
  }, [open]);

  useEscapeLayer(open, () => onClose(true));

  const activeProject = useMemo(
    () => projects.find((p) => p.id === activeProjectId) ?? null,
    [projects, activeProjectId],
  );

  // Filter strictly to active & paused projects (Active listed before Paused).
  const eligibleProjects = useMemo(() => {
    const active = projects.filter((p) => p.status === 'active');
    const paused = projects.filter((p) => p.status === 'paused');
    return [...active, ...paused];
  }, [projects]);

  const activeCount = useMemo(
    () => eligibleProjects.filter((p) => p.status === 'active').length,
    [eligibleProjects],
  );
  const pausedCount = useMemo(
    () => eligibleProjects.filter((p) => p.status === 'paused').length,
    [eligibleProjects],
  );

  const captureEval = useMemo(
    () => evaluateQuickCapture(query, projects, activeProjectId),
    [query, projects, activeProjectId],
  );
  const isCaptureMode = captureEval.parsed.isCaptureMode;
  const resolvedTargetProject =
    captureEval.resolution.kind === 'matched' ||
    captureEval.resolution.kind === 'fallback_literal'
      ? captureEval.resolution.project
      : null;
  const isRoutingToOtherProject =
    resolvedTargetProject !== null &&
    activeProject !== null &&
    resolvedTargetProject.id !== activeProject.id;
  const fallbackCandidates =
    captureEval.resolution.kind === 'fallback_literal' &&
    (captureEval.resolution.reason === 'ambiguous' ||
      captureEval.resolution.reason === 'empty_query')
      ? captureEval.resolution.candidates
      : captureEval.resolution.kind === 'no_active_project' &&
          (captureEval.resolution.reason === 'ambiguous' ||
            captureEval.resolution.reason === 'empty_query')
        ? captureEval.resolution.candidates
        : [];

  const filteredProjects = useMemo(() => {
    if (isCaptureMode) {
      return eligibleProjects;
    }
    const needle = query.trim().toLowerCase();
    if (!needle) {
      return eligibleProjects;
    }
    return eligibleProjects.filter((project) => {
      const nameMatch = project.name.toLowerCase().includes(needle);
      const contextMatch = project.contextNote.toLowerCase().includes(needle);
      const nextMatch = project.nextAction
        ? project.nextAction.title.toLowerCase().includes(needle)
        : false;
      return nameMatch || contextMatch || nextMatch;
    });
  }, [eligibleProjects, isCaptureMode, query]);

  // Keep selectedIndex within bounds when filter changes.
  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  const clampedIndex =
    filteredProjects.length === 0
      ? -1
      : Math.min(selectedIndex, filteredProjects.length - 1);

  useEffect(() => {
    if (!open || isCaptureMode || clampedIndex < 0) return;
    itemRefs.current[clampedIndex]?.scrollIntoView({ block: 'nearest' });
  }, [open, isCaptureMode, clampedIndex]);

  const submitQuickCapture = async () => {
    if (isSubmitting) return;
    if (!captureEval.canSubmit || !resolvedTargetProject) {
      setCaptureError(
        captureEval.validationError ?? 'Type a task title after +.',
      );
      return;
    }

    setCaptureError(null);
    setIsSubmitting(true);
    try {
      await onQuickCapture({
        title: captureEval.effectiveTitle,
        projectId: resolvedTargetProject.id,
        pinAsNext: captureEval.parsed.pinAsNext,
      });
      onClose(true);
    } catch {
      setCaptureError('Failed to add task. Please try again.');
      setIsSubmitting(false);
      inputRef.current?.focus();
    }
  };

  const handlePickCandidateChip = (projectName: string) => {
    setQuery((prev) => applyProjectCandidateToQuery(prev, projectName));
    setCaptureError(null);
    inputRef.current?.focus();
  };

  const handleSelect = (projectId: string) => {
    onSelectProject(projectId);
    onClose(true);
  };

  const trapTab = (e: KeyboardEvent<HTMLDivElement>) => {
    const focusable = dialogRef.current?.querySelectorAll<HTMLElement>(
      'input, button:not(:disabled)',
    );
    const first = focusable?.[0];
    const last = focusable?.[focusable.length - 1];
    if (!first || !last) return;
    const current = document.activeElement;
    if (e.shiftKey && (current === first || current === dialogRef.current)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && current === last) {
      e.preventDefault();
      first.focus();
    }
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Tab') {
      trapTab(e);
      return;
    }

    // Let Enter activate a focused button (Esc / Add) instead of selecting a project.
    if (
      e.key === 'Enter' &&
      (e.target as HTMLElement).closest('button:not([role="option"])')
    ) {
      return;
    }

    if (isCaptureMode) {
      if (e.key === 'Enter') {
        e.preventDefault();
        void submitQuickCapture();
      }
      return;
    }

    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (filteredProjects.length > 0) {
        setSelectedIndex((prev) => (prev + 1) % filteredProjects.length);
      }
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (filteredProjects.length > 0) {
        setSelectedIndex(
          (prev) => (prev - 1 + filteredProjects.length) % filteredProjects.length,
        );
      }
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const chosen = clampedIndex >= 0 ? filteredProjects[clampedIndex] : undefined;
      if (chosen) {
        handleSelect(chosen.id);
      }
    }
  };

  if (!open) {
    return null;
  }

  return (
    <div
      ref={dialogRef}
      // Focusable so clicks on empty areas keep keyboard focus inside the dialog.
      tabIndex={-1}
      role="dialog"
      aria-modal="true"
      aria-label="Quick Switcher and Quick Capture"
      onKeyDown={handleKeyDown}
      className="hud-shell flex w-full max-w-[400px] flex-col overflow-hidden outline-none"
    >
      {/* Search / Quick Capture Bar */}
      <div className="flex items-center gap-2.5 border-b border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.018)] px-[14px] py-[12px]">
        {isCaptureMode ? (
          <Plus
            className="h-[15px] w-[15px] shrink-0 text-[var(--amber)]"
            strokeWidth={2.4}
            aria-hidden="true"
          />
        ) : (
          <Search
            className="h-[15px] w-[15px] shrink-0 text-[#94a3b8]"
            strokeWidth={2}
            aria-hidden="true"
          />
        )}

        <input
          ref={inputRef}
          type="text"
          value={query}
          readOnly={isSubmitting}
          onChange={(e) => {
            setQuery(e.target.value);
            if (captureError) setCaptureError(null);
          }}
          placeholder="Switch project or type '+ task' to quick capture..."
          aria-label="Switch project or type + task title to quick capture"
          className="min-w-0 flex-1 border-none bg-transparent text-[13px] text-[var(--text-primary)] outline-none placeholder:text-[var(--text-muted)]"
        />

        <button
          type="button"
          onClick={() => onClose(true)}
          title="Close (Esc)"
          className="shrink-0 cursor-pointer rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[5px] py-[1px] font-mono text-[9.5px] leading-[1.3] text-[#94a3b8] transition-colors hover:bg-[rgba(255,255,255,0.12)] hover:text-[var(--text-primary)]"
        >
          Esc
        </button>
      </div>

      {isCaptureMode ? (
        <div className="flex flex-col gap-2 p-2.5">
          <button
            type="button"
            disabled={isSubmitting || !captureEval.canSubmit}
            onClick={() => {
              void submitQuickCapture();
            }}
            className="flex w-full cursor-pointer items-start justify-between gap-2.5 rounded-[7px] border border-[rgba(245,158,11,0.32)] bg-[rgba(245,158,11,0.09)] px-2.5 py-2.5 text-left transition-colors hover:bg-[rgba(245,158,11,0.15)] disabled:cursor-not-allowed disabled:opacity-60"
          >
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <div className="flex flex-wrap items-center gap-1.5 text-[11px] font-semibold text-[#fbbf24]">
                <span>Quick Capture</span>
                {resolvedTargetProject ? (
                  <>
                    <span className="text-[var(--text-muted)]">→</span>
                    <span
                      className="inline-block h-[7px] w-[7px] shrink-0 rounded-full"
                      style={{ backgroundColor: resolvedTargetProject.color }}
                    />
                    <span className="truncate text-[var(--text-primary)]">
                      {resolvedTargetProject.name}
                    </span>
                    {resolvedTargetProject.status === 'paused' ? (
                      <span className="shrink-0 rounded-[4px] border border-[rgba(255,255,255,0.10)] bg-[rgba(255,255,255,0.06)] px-[4px] py-[0.5px] font-mono text-[9px] font-medium text-[var(--text-secondary)]">
                        Paused
                      </span>
                    ) : null}
                  </>
                ) : (
                  <span className="text-[var(--danger)]">No active project</span>
                )}
                {captureEval.parsed.pinAsNext ? (
                  <span className="inline-flex shrink-0 items-center gap-0.5 rounded-[4px] border border-[rgba(245,158,11,0.38)] bg-[rgba(245,158,11,0.18)] px-[5px] py-[1px] font-mono text-[9.5px] font-semibold text-[#fbbf24]">
                    <Zap className="h-[9px] w-[9px] fill-current" aria-hidden="true" />
                    <span>Pin as Next</span>
                  </span>
                ) : null}
              </div>

              <div className="truncate text-[12.5px] font-medium text-[var(--text-primary)]">
                {captureEval.effectiveTitle || (
                  <span className="text-[var(--text-muted)]">
                    Type a task title (optional ! to pin, @proj to route)...
                  </span>
                )}
              </div>

              {isRoutingToOtherProject && activeProject ? (
                <div className="truncate font-mono text-[9.5px] text-[var(--text-secondary)]">
                  keeps {activeProject.name} active
                </div>
              ) : null}

              {captureEval.resolution.kind === 'fallback_literal' ? (
                <div className="truncate font-mono text-[9.5px] text-[#fbbf24]/90">
                  {captureEval.resolution.reason === 'ambiguous'
                    ? `Ambiguous "@${captureEval.resolution.query}" — capturing literally in ${captureEval.resolution.project.name}`
                    : captureEval.resolution.reason === 'empty_query'
                      ? `Type project after @ (or capture literally in ${captureEval.resolution.project.name})`
                      : captureEval.resolution.matchedDoneProjects.length > 0
                        ? `"@${captureEval.resolution.query}" is archived — capturing literally in ${captureEval.resolution.project.name}`
                        : `No project matches "@${captureEval.resolution.query}" — capturing literally in ${captureEval.resolution.project.name}`}
                </div>
              ) : null}
            </div>

            <span className="hud-tabular shrink-0 pt-0.5 font-mono text-[10px] text-[#fbbf24]">
              {isSubmitting
                ? captureEval.parsed.pinAsNext
                  ? 'Pinning...'
                  : 'Adding...'
                : captureEval.parsed.pinAsNext
                  ? '↵ Pin Next'
                  : '↵ Add'}
            </span>
          </button>

          {fallbackCandidates.length > 0 ? (
            <div
              className="flex flex-wrap items-center gap-1 px-0.5"
              aria-label="Matching project suggestions"
            >
              {fallbackCandidates.slice(0, 4).map((candidate) => (
                <button
                  key={candidate.id}
                  type="button"
                  onClick={() => handlePickCandidateChip(candidate.name)}
                  className="inline-flex cursor-pointer items-center gap-1 rounded-[5px] border border-[rgba(255,255,255,0.10)] bg-[rgba(255,255,255,0.04)] px-1.5 py-0.5 text-[10.5px] text-[var(--text-primary)] transition-colors hover:border-[rgba(245,158,11,0.38)] hover:bg-[rgba(245,158,11,0.12)]"
                >
                  <span
                    className="inline-block h-[6px] w-[6px] shrink-0 rounded-full"
                    style={{ backgroundColor: candidate.color }}
                    aria-hidden="true"
                  />
                  <span className="max-w-[120px] truncate">{candidate.name}</span>
                </button>
              ))}
              {fallbackCandidates.length > 4 ? (
                <span className="font-mono text-[9.5px] text-[var(--text-muted)]">
                  +{fallbackCandidates.length - 4} more
                </span>
              ) : null}
            </div>
          ) : null}

          {captureError ? (
            <div className="px-1 text-[11px] text-[var(--danger)]">{captureError}</div>
          ) : (
            <div className="hud-tabular flex items-center justify-between px-1 font-mono text-[10px] text-[var(--text-muted)]">
              <span className="truncate">
                {resolvedTargetProject
                  ? captureEval.parsed.pinAsNext
                    ? `Press Enter to pin as Next Action in ${resolvedTargetProject.name}`
                    : `Press Enter to add task to ${resolvedTargetProject.name}`
                  : 'Select an active project or type @project'}
              </span>
              <span className="shrink-0 pl-2">
                {captureEval.effectiveTitle.length}/{HUD_LIMITS.TASK_TITLE_MAX}
              </span>
            </div>
          )}
        </div>
      ) : (
        <>
          <div className="hud-tabular px-[14px] pb-[4px] pt-[9px] text-[10px] font-semibold uppercase tracking-[0.07em] text-[var(--text-muted)]">
            Projects ({activeCount} Active · {pausedCount} Paused)
          </div>

          <div
            role="listbox"
            aria-label="Project list"
            className="flex max-h-[260px] flex-col gap-[3px] overflow-y-auto px-[8px] pb-[8px]"
          >
            {filteredProjects.length > 0 ? (
              filteredProjects.map((project, idx) => {
                const isSelected = idx === clampedIndex;
                const isCurrent = project.id === activeProjectId;
                const isActiveStatus = project.status === 'active';

                return (
                  <button
                    key={project.id}
                    ref={(el) => {
                      itemRefs.current[idx] = el;
                    }}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    onMouseEnter={() => setSelectedIndex(idx)}
                    onFocus={() => setSelectedIndex(idx)}
                    onClick={() => handleSelect(project.id)}
                    className={`flex w-full cursor-pointer items-start justify-between gap-2.5 rounded-[7px] border px-[10px] py-[8.5px] text-left transition-colors ${
                      isSelected
                        ? 'border-[rgba(245,158,11,0.30)] bg-[rgba(245,158,11,0.09)]'
                        : 'border-transparent hover:bg-[var(--surface-hover)]'
                    }`}
                  >
                    <div className="flex min-w-0 flex-1 flex-col gap-[3px]">
                      <div className="flex items-center gap-[7px] text-[12.5px] font-semibold text-[var(--text-primary)]">
                        <span
                          className="inline-block h-[7px] w-[7px] shrink-0 rounded-full"
                          style={{ backgroundColor: project.color }}
                          aria-hidden="true"
                        />
                        <span className="min-w-0 truncate">{project.name}</span>
                        <span
                          className={`shrink-0 rounded-[4px] border px-[5px] py-[1px] font-mono text-[9.5px] font-medium ${
                            isActiveStatus
                              ? 'border-[rgba(16,185,129,0.25)] bg-[rgba(16,185,129,0.10)] text-[#6ee7b7]'
                              : 'border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.05)] text-[var(--text-secondary)]'
                          }`}
                        >
                          {isActiveStatus ? 'Active' : 'Paused'}
                        </span>
                        {isCurrent ? (
                          <span className="shrink-0 font-mono text-[9px] text-[var(--amber-light)]">
                            ●
                          </span>
                        ) : null}
                      </div>

                      <div className="truncate pl-[14px] text-[11.5px] text-[var(--text-secondary)]">
                        ↳{' '}
                        {project.nextAction
                          ? project.nextAction.title
                          : 'No open tasks'}
                      </div>
                    </div>

                    <div className="hud-tabular shrink-0 pt-[2px] font-mono text-[10.5px] text-[var(--text-muted)]">
                      {project.openTaskCount} {project.openTaskCount === 1 ? 'task' : 'tasks'}
                      {isSelected ? ' · ↵' : ''}
                    </div>
                  </button>
                );
              })
            ) : (
              <div className="rounded-[7px] px-3 py-5 text-center text-[12px] text-[var(--text-muted)]">
                No matching projects
              </div>
            )}
          </div>

          <div className="mx-[8px] mb-[9px] mt-[2px] flex items-center gap-2 rounded-[7px] border border-[rgba(255,255,255,0.07)] bg-[rgba(255,255,255,0.03)] px-[10px] py-[7px] text-[11px] text-[var(--text-secondary)]">
            <span className="shrink-0 font-bold text-[var(--amber)]">+</span>
            <span className="min-w-0 truncate">
              <kbd className="rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[4px] py-[0.5px] font-mono text-[9.5px] text-[#94a3b8]">
                + task
              </kbd>{' '}
              ·{' '}
              <kbd className="rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[4px] py-[0.5px] font-mono text-[9.5px] text-[#94a3b8]">
                + !task
              </kbd>{' '}
              pin ·{' '}
              <kbd className="rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[4px] py-[0.5px] font-mono text-[9.5px] text-[#94a3b8]">
                + @proj task
              </kbd>{' '}
              route
            </span>
          </div>
        </>
      )}

      {/* Footer shortcuts */}
      <div className="flex h-[30px] items-center justify-between border-t border-[rgba(255,255,255,0.06)] bg-[var(--surface-footer)] px-[11px] font-mono text-[10px] text-[var(--text-muted)]">
        <span className="flex items-center gap-1">
          <kbd className="rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[4px] py-[0.5px] text-[9.5px] text-[#94a3b8]">
            ↑
          </kbd>
          <kbd className="rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[4px] py-[0.5px] text-[9.5px] text-[#94a3b8]">
            ↓
          </kbd>
          <span>Navigate</span>
          <span className="mx-1 opacity-50">·</span>
          <kbd className="rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[4px] py-[0.5px] text-[9.5px] text-[#94a3b8]">
            ↵
          </kbd>
          <span>
            {isCaptureMode
              ? captureEval.parsed.pinAsNext
                ? 'Pin as Next'
                : 'Add task'
              : 'Select'}
          </span>
        </span>
        <span className="flex items-center gap-1">
          <kbd className="rounded-[3px] border border-[rgba(255,255,255,0.11)] bg-[rgba(255,255,255,0.06)] px-[4px] py-[0.5px] text-[9.5px] text-[#94a3b8]">
            Esc
          </kbd>
          <span>Close</span>
        </span>
      </div>
    </div>
  );
}
