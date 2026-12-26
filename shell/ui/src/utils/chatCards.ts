export interface ProjectOptionItem {
    id: string;
    title: string;
    category: string;
    rationale: string;
    impact: string;
    effort: string;
    execution_prompt: string;
    done_check?: string | null;
}

export interface ProjectOptionsData {
    repo_name?: string;
    options: ProjectOptionItem[];
}

export interface FollowupChipItem {
    label: string;
    prompt: string;
}

const PROJECT_OPTIONS_TAG_RE = /\[AEGIS_PROJECT_OPTIONS:([A-Za-z0-9+/=_-]+)\]/g;
const FOLLOWUPS_TAG_RE = /\[AEGIS_FOLLOWUPS:([^\]]+)\]/g;

function decodeBase64Utf8(b64: string): string | null {
    try {
        const normalized = b64.trim().replace(/-/g, '+').replace(/_/g, '/');
        const binary = atob(normalized);
        const bytes = new Uint8Array(binary.length);
        for (let i = 0; i < binary.length; i += 1) {
            bytes[i] = binary.charCodeAt(i);
        }
        return new TextDecoder('utf-8', { fatal: false }).decode(bytes);
    } catch {
        return null;
    }
}

export function extractProjectOptionsFromMessage(raw: string): {
    cleanContent: string;
    optionsData: ProjectOptionsData | null;
} {
    let optionsData: ProjectOptionsData | null = null;
    const cleanContent = raw
        .replace(PROJECT_OPTIONS_TAG_RE, (_match, b64: string) => {
            if (!optionsData) {
                const decoded = decodeBase64Utf8(b64);
                if (decoded) {
                    try {
                        const parsed = JSON.parse(decoded) as unknown;
                        if (parsed && typeof parsed === 'object') {
                            const obj = parsed as { repo_name?: unknown; options?: unknown };
                            if (Array.isArray(obj.options)) {
                                const valid = obj.options.filter(
                                    (item): item is ProjectOptionItem =>
                                        Boolean(item) &&
                                        typeof item === 'object' &&
                                        typeof (item as ProjectOptionItem).title === 'string' &&
                                        typeof (item as ProjectOptionItem).execution_prompt === 'string',
                                );
                                if (valid.length > 0) {
                                    optionsData = {
                                        repo_name: typeof obj.repo_name === 'string' ? obj.repo_name : undefined,
                                        options: valid,
                                    };
                                }
                            }
                        }
                    } catch {
                        // Ignore malformed options payload
                    }
                }
            }
            return '';
        })
        .replace(/\n{3,}/g, '\n\n')
        .trim();

    return { cleanContent, optionsData };
}

export function extractFollowupsFromMessage(raw: string): {
    cleanContent: string;
    followups: FollowupChipItem[];
} {
    const collected: FollowupChipItem[] = [];
    const seen = new Set<string>();

    const pushChips = (parsed: unknown) => {
        if (!Array.isArray(parsed)) return;
        for (const entry of parsed) {
            if (!entry || typeof entry !== 'object') continue;
            const item = entry as { label?: unknown; prompt?: unknown };
            const label = typeof item.label === 'string' ? item.label.trim() : '';
            const prompt = typeof item.prompt === 'string' ? item.prompt.trim() : '';
            if (!label || !prompt || seen.has(prompt)) continue;
            seen.add(prompt);
            collected.push({ label, prompt });
            if (collected.length >= 3) break;
        }
    };

    const cleanContent = raw
        .replace(FOLLOWUPS_TAG_RE, (_match, payload: string) => {
            const trimmed = payload.trim();
            let parsed: unknown = null;
            if (trimmed.startsWith('[')) {
                try {
                    parsed = JSON.parse(trimmed);
                } catch {
                    parsed = null;
                }
            }
            if (parsed === null) {
                const decoded = decodeBase64Utf8(trimmed);
                if (decoded) {
                    try {
                        parsed = JSON.parse(decoded);
                    } catch {
                        parsed = null;
                    }
                }
            }
            pushChips(parsed);
            return '';
        })
        .replace(/\n{3,}/g, '\n\n')
        .trim();

    return { cleanContent, followups: collected.slice(0, 3) };
}
