declare module 'expo-sqlite' {
  export interface SQLiteRunResult {
    changes: number;
    lastInsertRowId: number;
  }

  export interface SQLiteDatabase {
    execAsync(source: string): Promise<void>;
    runAsync(source: string, params?: unknown[]): Promise<SQLiteRunResult>;
    getAllAsync<T = Record<string, unknown>>(source: string, params?: unknown[]): Promise<T[]>;
    getFirstAsync<T = Record<string, unknown>>(source: string, params?: unknown[]): Promise<T | null>;
  }

  export function openDatabaseAsync(databaseName: string): Promise<SQLiteDatabase>;
}
