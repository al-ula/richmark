import init, { create_session } from "./pkg/richmark.js";
import { bindCustomProvider } from "./provider.js";
import type { Workspace } from "./provider.js";

import type {
  AppCommand, AppCommandPayloads, BrowserStorageLocation, CommandId, JsonValue, SidebarPanel,
} from "./commands.js";

export type {
  AppCommand, BrowserStorageLocation, CommandId, EditorCommand, JsonValue, KnownCommandId, SidebarPanel,
} from "./commands.js";

export type {
  BookActions, BookEntry, BookFile, BookMetadata, CustomProvider, BookWriteCondition, BookWriteResult, Workspace,
} from "./provider.js";

export type EditableSetting =
  | "sourceMode" | "launchBehavior" | "launchTargetsOverrideSession"
  | "theme" | "themeImport" | "keymap"
  | "footer" | "statusMetric" | "tabBar" | "uiFontFamily" | "uiFontSize"
  | "layout" | "pageSize" | "margins" | "editorFontFamily"
  | "paragraphFontSize" | "lineSpacing" | "paragraphSpacing" | "paragraphAlign" | "headingFontSize"
  | "softBreaks" | "hardBreakMarkers" | "collapsibleHeadings" | "frontmatterDisplay" | "frontmatterView";

type SettingCommandName = Extract<keyof AppCommandPayloads, `Set${string}`>
  | "AssignTheme" | "ImportThemeJson" | "ResetKeybinding";

export type StartupSetting = {
  [Name in Exclude<SettingCommandName, "SetReadOnly" | "SetSidebarOpen" | "SetSidebarPanel">]:
    { [Key in Name]: AppCommandPayloads[Key] };
}[Exclude<SettingCommandName, "SetReadOnly" | "SetSidebarOpen" | "SetSidebarPanel">] | "ResetKeymap" | "CycleStatusMetric";

export type TabBarMode = "auto" | "always" | "hidden";

export interface TitleBarUiOptions {
  visible?: boolean;
  sidebarToggle?: boolean;
  appMenu?: boolean;
  saveButton?: boolean;
  title?: boolean;
}

export interface SidebarUiOptions {
  enabled?: boolean;
  files?: boolean;
  outline?: boolean;
  open?: boolean;
  panel?: SidebarPanel;
}

export interface FooterUiOptions {
  visible?: boolean;
  sourceToggle?: boolean;
  cursorPosition?: boolean;
  statusMetric?: boolean;
  encoding?: boolean;
  zoom?: boolean;
}

export interface DialogsUiOptions {
  settings?: boolean;
  keymap?: boolean;
  commandPalette?: boolean;
}

export interface UiOptions {
  titleBar?: boolean | TitleBarUiOptions;
  sidebar?: boolean | SidebarUiOptions;
  tabBar?: TabBarMode;
  footer?: boolean | FooterUiOptions;
  dialogs?: boolean | DialogsUiOptions;
  contextMenu?: boolean;
}

export interface UiOptionsSnapshot {
  titleBar: Required<TitleBarUiOptions>;
  sidebar: { enabled: boolean; files: boolean; outline: boolean };
  tabBar: TabBarMode;
  footer: Required<FooterUiOptions>;
  dialogs: Required<DialogsUiOptions>;
  contextMenu: boolean;
}

type QueryResults = {
  SourceRevealed: boolean | null;
  SoftBreaksVisible: boolean;
  HardBreakMarkersVisible: boolean;
  CollapsibleHeadings: boolean;
  ActiveFrontmatterDisplay: AppCommandPayloads["SetFrontmatterDisplay"];
  ActiveFrontmatterView: AppCommandPayloads["SetFrontmatterView"];
  ActiveLaunchBehavior: AppCommandPayloads["SetLaunchBehavior"];
  LaunchTargetsOverrideSession: boolean;
  TabCount: number;
  ActiveTabIndex: number;
  ActiveTabIsBinary: boolean;
  ActiveTabIsReadOnly: boolean;
  ActiveWindowTitle: string;
  SidebarOpen: boolean;
  ActiveSidebarPanel: AppCommandPayloads["SetSidebarPanel"];
  FooterVisible: boolean;
  AlwaysShowTabBar: boolean;
  UiOptions: UiOptionsSnapshot;
  DisabledCommands: string[];
  ActiveStatusMetric: AppCommandPayloads["SetStatusMetric"];
  ActiveDocumentStats: JsonValue;
  ActiveOutlineHeadings: JsonValue;
  ActiveExternalChangePending: boolean;
  ThemeSettings: JsonValue;
  KeymapSettings: JsonValue;
  Tabs: JsonValue;
  ActiveDirectoryLocation: BrowserStorageLocation | null;
  ActiveStorageUsage: JsonValue;
};

export type CommandOutcome =
  | "executed" | "noOp" | "rejectedReadOnly" | "rejectedByPolicy"
  | "cancelled" | "unsupported" | "unregisteredCommand"
  | "mismatchedCommandType" | "targetHidden";

export interface RichmarkOptions {
  /** Font bytes keyed by filename. IBMPlexSans-Regular.ttf is required. */
  fonts: Readonly<Record<string, Uint8Array>>;
  /** Selects the session workspace. Defaults to memory. */
  workspace?: Workspace;
  /** Customizes built-in chrome visibility and available panels or dialogs. */
  ui?: UiOptions;
  /**
   * Applies settings in order before the editor is shown.
   * Use `{ SetLaunchBehavior: "empty_window" }` to start with zero tabs.
   */
  initialSettings?: readonly StartupSetting[];
  /** Controls which settings users can change. Book workspaces default to an empty allowlist. */
  editableSettings?: readonly EditableSetting[];
  /** Command IDs blocked for user input (shortcuts, menus, toolbars, slash menu, palette). Host dispatch bypasses this list. */
  disabledCommands?: readonly CommandId[];
  /** Selects the browser workspace when workspace is omitted. */
  restoreWorkspace?: boolean;
  uploadDocument?: () => void;
  downloadDocument?: (name: string, markdown: string) => void;
}

export interface RichmarkSession {
  /** Opens a new tab and makes it active. */
  openMarkdown(markdown: string, name?: string): void;
  /** Reads the active tab's current Markdown. Throws when there is no active Markdown tab. */
  getMarkdown(): string;
  /**
   * Dispatches a Richmark app command.
   * @example session.dispatch({ Editor: { InsertText: "Draft" } });
   * @example session.dispatch({ Editor: "Undo" });
   */
  dispatch(command: AppCommand): CommandOutcome;
  query<Query extends keyof QueryResults>(query: Query): QueryResults[Query];
  query(query: { Editor: "ToolbarState" }): JsonValue;
  /** Updates built-in chrome visibility and available panels or dialogs at runtime. */
  setUi(ui: UiOptions): void;
  /** Replaces the list of command IDs blocked for user input at runtime. */
  setDisabledCommands(commands: readonly CommandId[]): void;
  /** Queues the same file import used by the standalone picker. */
  importFile(name: string, bytes: Uint8Array): CommandOutcome;
  flush(): void;
  /** Releases the editor window. Calling dispose again is safe. */
  dispose(): void;
}

let initialization: ReturnType<typeof init> | undefined;

/** Creates one active session per browser document. Use an iframe for an embedded layout. */
export async function createRichmark(options: RichmarkOptions): Promise<RichmarkSession> {
  initialization ??= init().catch((error: unknown) => {
    initialization = undefined;
    throw error;
  });
  await initialization;

  const workspace = options.workspace ?? { kind: options.restoreWorkspace ? "browser" : "memory" };
  const provider = workspace.kind === "host"
    ? bindCustomProvider(workspace.provider, workspace.actions)
    : undefined;
  const workspaceConfig = workspace.kind === "host"
    ? { kind: "host", name: workspace.name, initialPath: workspace.initialPath, actions: provider?.actions }
    : workspace;
  const config = JSON.stringify({
    workspace: workspaceConfig,
    ui: options.ui,
    initialSettings: options.initialSettings,
    editableSettings: options.editableSettings,
    disabledCommands: options.disabledCommands,
  });
  let session: Awaited<ReturnType<typeof create_session>> | undefined = await create_session(
    options.fonts,
    config,
    options.uploadDocument,
    options.downloadDocument,
    provider?.request,
  );

  function activeSession() {
    if (!session) {
      throw new Error("Richmark session is disposed");
    }
    return session;
  }

  function dispatch(command: AppCommand): CommandOutcome {
    return activeSession().dispatch(JSON.stringify(command)) as CommandOutcome;
  }

  return Object.freeze({
    openMarkdown(markdown: string, name = "Untitled") {
      const outcome = dispatch({ OpenDocument: { title: name, source: markdown } });
      if (outcome !== "executed") {
        throw new Error(`Could not open Markdown: ${outcome}`);
      }
    },
    getMarkdown: () => activeSession().get_markdown(),
    dispatch,
    query: (query: keyof QueryResults | { Editor: "ToolbarState" }) =>
      JSON.parse(activeSession().query(JSON.stringify(query))),
    setUi(ui: UiOptions) {
      activeSession().set_ui(JSON.stringify(ui));
    },
    setDisabledCommands(commands: readonly CommandId[]) {
      activeSession().set_disabled_commands(JSON.stringify(commands));
    },
    importFile: (name: string, bytes: Uint8Array) =>
      activeSession().import_file(name, bytes) as CommandOutcome,
    flush: () => activeSession().flush(),
    dispose() {
      if (session) {
        try {
          session.dispose();
        } finally {
          session.free();
          session = undefined;
        }
      }
    },
  });
}
