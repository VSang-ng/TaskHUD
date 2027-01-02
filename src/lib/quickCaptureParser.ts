import { HUD_LIMITS } from './constants';
import type { ProjectSummaryDto } from '../types/hud';

export interface ParsedQuickCapture {
  isCaptureMode: boolean;
  rawBody: string;
  pinAsNext: boolean;
  /** `null` when no `@` modifier was present; string (possibly empty) when `@` was typed. */
  projectQuery: string | null;
  /** Exact raw `@...` slice in `rawBody` (e.g. `@api` or `@"Alpha API"`) for safe literal fallback. */
  rawProjectToken: string | null;
  hasUnclosedQuote: boolean;
  /** Task title with consumed modifiers stripped (and leading `\!` / `\@` unescaped). */
  title: string;
}

export type QuickCaptureTargetResolution =
  | {
      kind: 'matched';
      project: ProjectSummaryDto;
      viaModifier: boolean;
    }
  | {
      kind: 'fallback_literal';
      reason: 'ambiguous' | 'not_found' | 'empty_query';
      query: string;
      project: ProjectSummaryDto;
      candidates: ProjectSummaryDto[];
      matchedDoneProjects: ProjectSummaryDto[];
    }
  | {
      kind: 'no_active_project';
      reason?: 'ambiguous' | 'not_found' | 'empty_query';
      query?: string;
      candidates: ProjectSummaryDto[];
      matchedDoneProjects: ProjectSummaryDto[];
    };

export interface QuickCaptureEvaluation {
  parsed: ParsedQuickCapture;
  /** Final title that will actually be saved (equals literal fallback when `@project` is ambiguous/unmatched). */
  effectiveTitle: string;
  resolution: QuickCaptureTargetResolution;
  validationError: string | null;
  canSubmit: boolean;
}

export interface QuickCapturePayload {
  title: string;
  projectId: string;
  pinAsNext: boolean;
}

function unescapeLeadingModifier(text: string): string {
  if (text.startsWith('\\!') || text.startsWith('\\@')) {
    return text.slice(1);
  }
  return text;
}

/**
 * Pure parser for Quick Switcher Capture Mode (`+ ...`):
 * - `+ !task` / `+ ! task`: sets `pinAsNext = true`
 * - `+ @proj task` / `+ @"Multi Word" task`: sets `projectQuery`
 * - Supports combining `!` and `@proj` in either order (each consumed at most once).
 * - Leading `\!` or `\@` after modifiers unescapes to literal `!` or `@`.
 */
export function parseQuickCaptureInput(rawInput: string): ParsedQuickCapture {
  const trimmedStart = rawInput.trimStart();
  if (!trimmedStart.startsWith('+')) {
    return {
      isCaptureMode: false,
      rawBody: '',
      pinAsNext: false,
      projectQuery: null,
      rawProjectToken: null,
      hasUnclosedQuote: false,
      title: '',
    };
  }

  const rawBody = trimmedStart.slice(1).trimStart();
  let rest = rawBody;
  let pinAsNext = false;
  let projectQuery: string | null = null;
  let rawProjectToken: string | null = null;
  let hasUnclosedQuote = false;

  // Consume at most one `!` and at most one `@project` in either order.
  for (let i = 0; i < 2; i += 1) {
    if (!pinAsNext && rest.startsWith('!')) {
      pinAsNext = true;
      rest = rest.slice(1).trimStart();
      continue;
    }

    if (projectQuery === null && rest.startsWith('@')) {
      const afterAt = rest.slice(1);
      if (afterAt.startsWith('"')) {
        const closingIdx = afterAt.indexOf('"', 1);
        if (closingIdx === -1) {
          hasUnclosedQuote = true;
          projectQuery = afterAt.slice(1);
          rawProjectToken = rest;
          rest = '';
        } else {
          projectQuery = afterAt.slice(1, closingIdx);
          rawProjectToken = rest.slice(0, closingIdx + 2);
          rest = afterAt.slice(closingIdx + 1).trimStart();
        }
      } else {
        const wsMatch = /\s/.exec(afterAt);
        if (wsMatch) {
          projectQuery = afterAt.slice(0, wsMatch.index);
          rawProjectToken = rest.slice(0, wsMatch.index + 1);
          rest = afterAt.slice(wsMatch.index).trimStart();
        } else {
          projectQuery = afterAt;
          rawProjectToken = rest;
          rest = '';
        }
      }
      continue;
    }

    break;
  }

  const title = unescapeLeadingModifier(rest.trim());

  return {
    isCaptureMode: true,
    rawBody,
    pinAsNext,
    projectQuery,
    rawProjectToken,
    hasUnclosedQuote,
    title,
  };
}

function getEligibleProjects(
  projects: readonly ProjectSummaryDto[],
): ProjectSummaryDto[] {
  const active = projects.filter((p) => p.status === 'active');
  const paused = projects.filter((p) => p.status === 'paused');
  return [...active, ...paused];
}

function buildLiteralFallbackTitle(parsed: ParsedQuickCapture): string {
  const token = parsed.rawProjectToken?.trim() ?? '';
  if (!token) {
    return parsed.title;
  }
  return parsed.title ? `${token} ${parsed.title}` : token;
}

/**
 * Resolves the target project for a parsed Quick Capture input.
 * - Matches case-insensitively against `active` and `paused` project names (exact first, then substring).
 * - If `@project` is ambiguous, unmatched, or bare `@`, safely falls back to the active project
 *   with literal text (preserving the raw `@token` in the title) so fast keyboard capture is never broken.
 */
export function resolveQuickCaptureTarget(
  parsed: ParsedQuickCapture,
  projects: readonly ProjectSummaryDto[],
  activeProjectId: string | null,
): QuickCaptureTargetResolution {
  const eligible = getEligibleProjects(projects);
  const activeProject =
    (activeProjectId
      ? projects.find((p) => p.id === activeProjectId)
      : undefined) ?? null;

  if (parsed.projectQuery === null) {
    if (activeProject) {
      return { kind: 'matched', project: activeProject, viaModifier: false };
    }
    return {
      kind: 'no_active_project',
      candidates: eligible,
      matchedDoneProjects: [],
    };
  }

  const query = parsed.projectQuery.trim();
  if (query.length === 0) {
    if (activeProject) {
      return {
        kind: 'fallback_literal',
        reason: 'empty_query',
        query: '',
        project: activeProject,
        candidates: eligible,
        matchedDoneProjects: [],
      };
    }
    return {
      kind: 'no_active_project',
      reason: 'empty_query',
      query: '',
      candidates: eligible,
      matchedDoneProjects: [],
    };
  }

  const needle = query.toLowerCase();

  const exactMatches = eligible.filter(
    (p) => p.name.trim().toLowerCase() === needle,
  );
  if (exactMatches.length === 1 && exactMatches[0]) {
    return { kind: 'matched', project: exactMatches[0], viaModifier: true };
  }
  if (exactMatches.length > 1) {
    return activeProject
      ? {
          kind: 'fallback_literal',
          reason: 'ambiguous',
          query,
          project: activeProject,
          candidates: exactMatches,
          matchedDoneProjects: [],
        }
      : {
          kind: 'no_active_project',
          reason: 'ambiguous',
          query,
          candidates: exactMatches,
          matchedDoneProjects: [],
        };
  }

  const substringMatches = eligible.filter((p) =>
    p.name.toLowerCase().includes(needle),
  );
  if (substringMatches.length === 1 && substringMatches[0]) {
    return {
      kind: 'matched',
      project: substringMatches[0],
      viaModifier: true,
    };
  }
  if (substringMatches.length > 1) {
    return activeProject
      ? {
          kind: 'fallback_literal',
          reason: 'ambiguous',
          query,
          project: activeProject,
          candidates: substringMatches,
          matchedDoneProjects: [],
        }
      : {
          kind: 'no_active_project',
          reason: 'ambiguous',
          query,
          candidates: substringMatches,
          matchedDoneProjects: [],
        };
  }

  const matchedDoneProjects = projects.filter(
    (p) => p.status === 'done' && p.name.toLowerCase().includes(needle),
  );

  return activeProject
    ? {
        kind: 'fallback_literal',
        reason: 'not_found',
        query,
        project: activeProject,
        candidates: eligible,
        matchedDoneProjects,
      }
    : {
        kind: 'no_active_project',
        reason: 'not_found',
        query,
        candidates: eligible,
        matchedDoneProjects,
      };
}

/**
 * Evaluates raw Quick Switcher input into parsed modifiers, resolved target, effective title,
 * and submit readiness.
 */
export function evaluateQuickCapture(
  rawInput: string,
  projects: readonly ProjectSummaryDto[],
  activeProjectId: string | null,
): QuickCaptureEvaluation {
  const parsed = parseQuickCaptureInput(rawInput);
  const resolution = resolveQuickCaptureTarget(
    parsed,
    projects,
    activeProjectId,
  );

  const effectiveTitle =
    resolution.kind === 'fallback_literal'
      ? buildLiteralFallbackTitle(parsed)
      : parsed.title;

  let validationError: string | null = null;
  if (!parsed.isCaptureMode) {
    validationError = null;
  } else if (resolution.kind === 'no_active_project') {
    validationError = 'No active project to add task to.';
  } else if (parsed.hasUnclosedQuote && resolution.kind === 'matched') {
    validationError = 'Close the quote around the project name, then type a task title.';
  } else if (effectiveTitle.length === 0) {
    validationError = 'Type a task title after +.';
  } else if (effectiveTitle.length > HUD_LIMITS.TASK_TITLE_MAX) {
    validationError = `Task title must be at most ${HUD_LIMITS.TASK_TITLE_MAX} characters.`;
  }

  return {
    parsed,
    effectiveTitle,
    resolution,
    validationError,
    canSubmit: parsed.isCaptureMode && validationError === null,
  };
}

/**
 * Rewrites the `@...` token inside a Quick Capture query when the user clicks a disambiguation
 * candidate chip, preserving `!` and the remaining task title.
 */
export function applyProjectCandidateToQuery(
  rawInput: string,
  projectName: string,
): string {
  const parsed = parseQuickCaptureInput(rawInput);
  if (!parsed.isCaptureMode) {
    return rawInput;
  }

  const needsQuotes = /\s/.test(projectName);
  const formattedToken = needsQuotes
    ? `@"${projectName.replace(/"/g, '')}"`
    : `@${projectName}`;
  const pinPrefix = parsed.pinAsNext ? '!' : '';
  const tail = parsed.title ? ` ${parsed.title}` : ' ';
  return `+ ${pinPrefix}${formattedToken}${tail}`;
}
