/** A value encoded by Richmark's JSON command and query protocol. */
export type JsonValue =
  | null | boolean | number | string
  | JsonValue[] | { [key: string]: JsonValue };

// Serde encodes payload variants as an object with exactly one tag.
type TaggedCommand<Payloads> = {
  [Name in keyof Payloads]: { [Tag in Name]: Payloads[Name] } &
    { [Other in Exclude<keyof Payloads, Name>]?: never };
}[keyof Payloads];

type Margins = { top: number; right: number; bottom: number; left: number };
type TextAlign = "Left" | "Center" | "Right" | "Justify";
type FrontmatterDisplay = "expanded" | "collapsed" | "hidden";
type FrontmatterView = "fields" | "source";
type LaunchBehavior = "restore_session" | "new_document";
export type SidebarPanel = "outline" | "files";
type StatusMetric = "words" | "characters" | "words_and_characters";
type ThemeMode = "light" | "dark";

type MountableStorageLocation = { kind: "web_storage" } | { kind: "memory"; id: string };
export type BrowserStorageLocation = MountableStorageLocation | { kind: "host"; id: string };

type AppCommandPayloads = {
  SetSourceRevealed: boolean;
  SetReadOnly: boolean;
  SetSoftBreaksVisible: boolean;
  SetHardBreakMarkersVisible: boolean;
  SetCollapsibleHeadings: boolean;
  SetFrontmatterDisplay: FrontmatterDisplay;
  SetFrontmatterView: FrontmatterView;
  SetLaunchBehavior: LaunchBehavior;
  SetLaunchTargetsOverrideSession: boolean;
  OpenDocument: { title: string; source: string; path?: string | null };
  OpenBinaryNotice: { title: string; path?: string | null };
  ExternalFileChanged: { tab_id: number; source: string };
  ReloadFromDisk: number;
  DismissExternalChange: number;
  SelectTab: number;
  CloseTab: number;
  ForceCloseTab: number;
  SaveAndClose: { save_tab_ids: number[]; close_tab_id?: number | null; close_window?: boolean };
  PromotePreviewTab: number;
  SetSidebarOpen: boolean;
  SetSidebarPanel: SidebarPanel;
  OpenDirectory: MountableStorageLocation;
  ToggleDirectoryEntry: string;
  CreateDirectoryFile: { parent: string; name: string };
  CreateDirectoryFolder: { parent: string; name: string };
  RenameDirectoryEntry: { path: string; new_name: string };
  MoveDirectoryEntry: { from: string; to_parent: string };
  DuplicateDirectoryEntry: string;
  DeleteDirectoryEntry: string;
  TrashDirectoryEntry: string;
  CopyPathToClipboard: { path: string; relative: boolean };
  ExpandAllDirectories: string;
  CollapseAllDirectories: string;
  OpenEntry: { path: string; preview: boolean };
  SetFooterVisible: boolean;
  SetAlwaysShowTabBar: boolean;
  SetStatusMetric: StatusMetric;
  JumpToOffset: number;
  ActivateLink: string;
  ImportThemeJson: string;
  AssignTheme: { mode: ThemeMode; name: string };
  SetThemeSelection: "auto" | ThemeMode;
  SetLayoutMode: "fill" | "paper_continuous" | "paper_paged";
  SetPageSize: "letter" | "a4" | "legal";
  SetMargins: Margins;
  SetLineSpacing: number;
  SetParagraphSpacing: number;
  SetParagraphAlign: TextAlign;
  SetParagraphFontSize: number;
  SetHeadingFontSize: { level: number; size_pt: number };
  SetEditorFontFamily: string | null;
  SetUiFontFamily: string | null;
  SetUiFontSize: number | null;
  SetKeybinding: { action_id: string; keys: string[] };
  ResetKeybinding: string;
  CreateBookNote: { path: string; relative_path: string };
  Editor: EditorCommand;
};

/** App commands accepted by a browser session. Availability can depend on workspace and editor state. */
export type AppCommand =
  | "NewTab"
  | "SaveDocument"
  | "SaveDocumentAs"
  | "ExportDocument"
  | "ClearWebStorage"
  | "RequestCloseWindow"
  | "DiscardAndCloseWindow"
  | "CloseDirectory"
  | "RefreshDirectory"
  | "CycleStatusMetric"
  | "ResetSettings"
  | "ResetKeymap"
  | "NavigateBack"
  | "NavigateForward"
  | TaggedCommand<AppCommandPayloads>;

type PageSpec = {
  width_pt: number;
  height_pt: number;
  margins_pt: Margins;
  page_gap_pt: number;
  desk_margin_pt: number;
};

type PathSegment = { Block: number } | { TableCell: { table_id: number; row: number; col: number } };
type DocPos = { path: PathSegment[]; offset: number };
type DocumentSelection =
  | {
      Text: {
        anchor: DocPos;
        focus: DocPos;
        affinity: "Upstream" | "Downstream";
        goal_x?: number | null;
        stored_marks?: JsonValue;
      };
    }
  | {
      TableCells: {
        table_id: number;
        anchor_cell: [number, number];
        focus_cell: [number, number];
      };
    };

type MoveDirection = "Backward" | "Forward" | "Up" | "Down";
type MoveUnit = "Grapheme" | "Word" | "Paragraph" | "Line" | "LineBoundary" | "DocumentBoundary";
type MarkKind =
  | "Bold" | "Italic" | "Underline" | "Strikethrough" | "InlineCode" | "Superscript" | "Subscript";
type LinkTarget = { href: string; title?: string | null };
type ListKind = "Bullet" | "Checklist" | { Ordered: "Decimal" | "LowerAlpha" | "LowerRoman" };
type ColumnSpec = "Auto" | { FixedPt: number } | { Ratio: number };

type EditorCommandPayloads = {
  SetHorizontalLayout: "Fill" | { Paper: PageSpec } | { Paged: PageSpec };
  SetMargins: Margins;
  SetZoom: number;
  AdjustZoom: number;
  AdjustZoomAt: { delta: number; viewport_x: number; viewport_y: number };
  ScrollBy: { delta_x: number; delta_y: number };
  SetHeadingCollapseDefault: { block_id: number; collapsed: boolean };
  SetSelection: DocumentSelection | null;
  SelectWordAt: DocPos;
  MoveCaret: { direction: MoveDirection; unit: MoveUnit; extend_selection: boolean };
  CopyCodeBlock: number;
  ActivateCodeBlockLanguage: { block_id: number };
  OpenLink: string;
  ActivateSmartChip: { block_id: number; object_id: number };
  ToggleHeadingCollapsed: number;
  InsertText: string;
  ReplaceText: { range: { start: DocPos; end: DocPos }; text: string };
  InsertInlineObject: JsonValue;
  ReplaceWithInlineObject: { range: { start: DocPos; end: DocPos }; object: JsonValue };
  ToggleChecklistItem: number;
  ResizeInlineImage: { block_id: number; object_id: number; width_pt: number; height_pt: number };
  UpdateInlineImage: { block_id: number; object_id: number; asset_id: string; alt: string };
  DeleteInlineObject: { block_id: number; object_id: number };
  Delete: { direction: MoveDirection; unit: MoveUnit };
  ToggleMark: MarkKind;
  SetInlineStyle: JsonValue;
  AdjustFontSize: number;
  SetLink: LinkTarget | null;
  UpdateLinkRange: {
    block_id: number;
    range: { start: number; end: number };
    text?: string | null;
    target?: LinkTarget | null;
  };
  SetBlockStyle: JsonValue;
  UpdateNamedStyle: { style_id: number; style: JsonValue };
  SetHeading: number | null;
  ToggleList: ListKind;
  SetCodeBlockLanguage: string | null;
  SetCodeBlockLanguageFor: { block_id: number; language?: string | null };
  DeleteBlock: { block_id: number };
  InsertTable: { rows: number; columns: number; with_header: boolean };
  SetTextAlign: TextAlign;
  PasteHtml: { html: string; plain_text?: string | null };
  PasteFragment: { fragment: JsonValue; html_fallback?: string | null; plain_text?: string | null };
  PasteText: string;
  SetTableColumns: { table_id: number; columns: ColumnSpec[] };
  InsertTableRow: { after: boolean };
  InsertTableColumn: { after: boolean };
  NavigateTableCell: { forward: boolean };
  Navigation: JsonValue;
  Grid: JsonValue;
  Component: JsonValue;
  Structure: JsonValue;
  Anchor: JsonValue;
};

/** Editor commands dispatched as `{ Editor: command }`. Complex model payloads use their Rust JSON representation. */
export type EditorCommand =
  | "ResetZoom"
  | "ToggleDebugOverlay"
  | "ClearSelection"
  | "SelectAll"
  | "CopySelection"
  | "Undo"
  | "Redo"
  | "SplitBlock"
  | "ExitBlock"
  | "InsertSoftBreak"
  | "Indent"
  | "Outdent"
  | "ClearFormatting"
  | "ToggleBlockquote"
  | "ToggleCodeBlock"
  | "InsertHorizontalRule"
  | "DeleteTableRow"
  | "DeleteTableColumn"
  | "MergeTableCells"
  | "SplitTableCell"
  | TaggedCommand<EditorCommandPayloads>;
