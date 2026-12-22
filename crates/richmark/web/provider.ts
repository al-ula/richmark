/** A child in a book directory. Names are single relative path segments. */
export interface BookEntry {
  name: string;
  kind: "file" | "directory";
  size: number;
}

export interface BookMetadata {
  kind: "file" | "directory";
  size: number;
  readOnly: boolean;
  revision?: string;
}

export interface BookFile {
  metadata: BookMetadata & { kind: "file" };
  bytes: Uint8Array;
}

export type BookWriteCondition =
  | { kind: "revision"; revision: string }
  | { kind: "createNew" };

export type BookWriteResult =
  | { status: "saved"; revision: string }
  | { status: "conflict"; revision?: string; bytes?: Uint8Array }
  | { status: "alreadyExists" };

type Awaitable<Value> = Value | Promise<Value>;

/**
 * Storage supplied by a host workspace. All paths are relative to the workspace root.
 * The root directory is represented by an empty string.
 */
export interface CustomProvider {
  list(path: string): Awaitable<readonly BookEntry[]>;
  stat(path: string): Awaitable<BookMetadata | null>;
  /** Writable files must return their current revision. */
  read(path: string): Awaitable<BookFile>;
  /** Enforce the condition atomically and return the new revision after saving. */
  write?(path: string, bytes: Uint8Array, condition: BookWriteCondition): Awaitable<BookWriteResult>;
  createDirectory?(path: string, recursive: boolean): Awaitable<void>;
  rename?(from: string, to: string): Awaitable<void>;
  copy?(from: string, to: string): Awaitable<void>;
  delete?(path: string): Awaitable<void>;
}

export interface BookActions {
  save?: boolean;
  saveAs?: boolean;
  create?: boolean;
  rename?: boolean;
  moveEntries?: boolean;
  duplicate?: boolean;
  delete?: boolean;
  upload?: boolean;
  export?: boolean;
}

export type Workspace =
  | { kind: "memory" }
  | { kind: "browser" }
  | { kind: "host"; name: string; initialPath?: string; provider: CustomProvider; actions?: BookActions };

type Request =
  | { operation: "list" | "stat" | "read" | "delete"; path: string }
  | { operation: "write"; path: string; condition: BookWriteCondition }
  | { operation: "createDirectory"; path: string; recursive: boolean }
  | { operation: "rename" | "copy"; from: string; to: string };

function response(value: unknown, bytes?: Uint8Array) {
  return { value: JSON.stringify(value), bytes };
}

export function bindCustomProvider(provider: CustomProvider, configured: BookActions = {}) {
  const actions = { save: provider.write !== undefined, ...configured };
  if (
    ((actions.save || actions.saveAs || actions.create || actions.upload) && !provider.write) ||
    (actions.create && !provider.createDirectory) ||
    ((actions.rename || actions.moveEntries) && !provider.rename) ||
    (actions.duplicate && !provider.copy) ||
    (actions.delete && !provider.delete)
  ) {
    throw new Error("The custom provider is missing a method for an enabled action");
  }

  return {
    actions,
    async request(json: string, bytes?: Uint8Array) {
      const request: Request = JSON.parse(json);
      switch (request.operation) {
        case "list":
          return response(await provider.list(request.path));
        case "stat":
          return response(await provider.stat(request.path));
        case "read": {
          const file = await provider.read(request.path);
          return response(file.metadata, file.bytes);
        }
        case "write":
          if (provider.write && bytes) {
            const result = await provider.write(request.path, bytes, request.condition);
            return result.status === "conflict"
              ? response({ status: result.status, revision: result.revision }, result.bytes)
              : response(result);
          }
          break;
        case "createDirectory":
          if (provider.createDirectory) {
            await provider.createDirectory(request.path, request.recursive);
            return response(null);
          }
          break;
        case "rename":
          if (provider.rename) {
            await provider.rename(request.from, request.to);
            return response(null);
          }
          break;
        case "copy":
          if (provider.copy) {
            await provider.copy(request.from, request.to);
            return response(null);
          }
          break;
        case "delete":
          if (provider.delete) {
            await provider.delete(request.path);
            return response(null);
          }
          break;
      }
      throw new Error(`The custom provider does not support ${request.operation}`);
    },
  };
}
