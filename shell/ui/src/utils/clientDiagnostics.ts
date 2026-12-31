const MAX_CLIENT_ERRORS = 50;
const MAX_ERROR_LEN = 400;

const buffer: string[] = [];
let installed = false;

function formatArg(arg: unknown): string {
    if (arg instanceof Error) {
        return arg.message || arg.name || 'Error';
    }
    if (typeof arg === 'string') {
        return arg;
    }
    try {
        return JSON.stringify(arg);
    } catch {
        return String(arg);
    }
}

export function recordClientError(message: string): void {
    const trimmed = message.trim();
    if (!trimmed) return;
    const entry = `${new Date().toISOString()} ${trimmed}`.slice(0, MAX_ERROR_LEN);
    buffer.push(entry);
    if (buffer.length > MAX_CLIENT_ERRORS) {
        buffer.splice(0, buffer.length - MAX_CLIENT_ERRORS);
    }
}

export function getRecentClientErrors(): string[] {
    return [...buffer];
}

export function clearClientErrors(): void {
    buffer.length = 0;
}

export function installClientDiagnostics(): void {
    if (installed || typeof window === 'undefined') return;
    installed = true;

    const originalConsoleError = console.error.bind(console);
    console.error = (...args: unknown[]) => {
        try {
            recordClientError(args.map(formatArg).join(' '));
        } catch {
            // Never break console.error callers
        }
        originalConsoleError(...args);
    };

    window.addEventListener('error', (event) => {
        recordClientError(`window.error: ${event.message || 'Unknown error'}`);
    });

    window.addEventListener('unhandledrejection', (event) => {
        recordClientError(`unhandledrejection: ${formatArg(event.reason)}`);
    });
}
