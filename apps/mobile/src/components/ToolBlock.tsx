import { Ionicons } from '@expo/vector-icons';
import { useMemo, useState } from 'react';
import { ActivityIndicator, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';

import {
  parseUnifiedGitDiff,
  type UnifiedDiffDocument,
  type UnifiedDiffLine,
} from '../screens/gitDiff';
import { useAppTheme, type AppTheme } from '../theme';

interface ToolBlockProps {
  command: string;
  status: 'running' | 'complete' | 'error';
  icon?: keyof typeof Ionicons.glyphMap;
}

export function ToolBlock({
  command,
  status,
  icon = 'terminal-outline',
}: ToolBlockProps) {
  const theme = useAppTheme();
  const { colors } = theme;
  const styles = useMemo(() => createStyles(theme), [theme]);
  const statusIcon: keyof typeof Ionicons.glyphMap | null =
    status === 'running'
      ? null
      : status === 'complete'
        ? 'checkmark'
        : 'close';

  const statusColor = status === 'running'
    ? colors.statusRunning
    : status === 'complete'
      ? colors.statusComplete
      : colors.statusError;

  return (
    <View style={styles.container}>
      <Ionicons name={icon} size={14} color={colors.textSecondary} />
      <Text style={styles.command} numberOfLines={1}>
        {command}
      </Text>
      {status === 'running' ? (
        <ActivityIndicator size="small" color={statusColor} />
      ) : statusIcon ? (
        <Ionicons name={statusIcon} size={14} color={statusColor} />
      ) : null}
    </View>
  );
}

/**
 * A unified diff is only worth rendering inline once it carries at least one
 * hunk/file body. The chat bridge currently only forwards changed paths for
 * file-change/tool items (see chatMapping.ts), so this guard keeps the inline
 * viewer dormant until a real patch string actually appears on the wire.
 */
export function looksLikeUnifiedDiff(value: string): boolean {
  if (!value.includes('@@')) {
    return false;
  }
  return /^@@ -\d/m.test(value) || /^diff --git /m.test(value);
}

/**
 * Pull a unified-diff/patch body out of a timeline entry's detail lines. Detail
 * lines arrive pre-split (one string per line) so we rejoin and validate that a
 * real hunk header is present before handing it to the parser. Returns null when
 * no patch is available (the common case today).
 */
export function extractUnifiedDiffFromDetails(details: string[]): string | null {
  if (details.length === 0) {
    return null;
  }
  const joined = details.join('\n');
  return looksLikeUnifiedDiff(joined) ? joined : null;
}

/** Cap the expanded body height so a huge diff scrolls instead of inflating the list. */
const DIFF_EXPANDED_MAX_HEIGHT = 320;

interface CollapsibleDiffBlockProps {
  /** Raw unified-diff/patch text (e.g. `diff --git ...` / `@@ -a,b +c,d @@`). */
  diff: string;
  /** Optional fallback path shown in the header when the diff omits one. */
  fallbackPath?: string;
  /** Render expanded on first mount. Defaults to collapsed to keep the list light. */
  defaultExpanded?: boolean;
}

/**
 * Inline, collapsible viewer for a unified diff attached to a file-change/tool
 * item. Collapsed by default: the header shows the file path plus +adds/-dels;
 * expanding reveals syntax-tinted (green add / red remove) monospace lines.
 * Reuses the shared `parseUnifiedGitDiff` parser so it stays in lockstep with
 * GitScreen and adds no new dependencies.
 */
export function CollapsibleDiffBlock({
  diff,
  fallbackPath,
  defaultExpanded = false,
}: CollapsibleDiffBlockProps) {
  const theme = useAppTheme();
  const styles = useMemo(() => createStyles(theme), [theme]);
  const [expanded, setExpanded] = useState(defaultExpanded);

  const document: UnifiedDiffDocument = useMemo(
    () => parseUnifiedGitDiff(diff),
    [diff]
  );

  if (document.files.length === 0) {
    return null;
  }

  const headerPath =
    document.files.length === 1
      ? document.files[0].displayPath
      : `${document.files[0].displayPath} +${String(document.files.length - 1)} more`;

  return (
    <View style={styles.diffCard}>
      <Pressable
        onPress={() => setExpanded((previous) => !previous)}
        accessibilityRole="button"
        accessibilityState={{ expanded }}
        accessibilityLabel={`Diff for ${headerPath || fallbackPath || 'changed file'}`}
        accessibilityHint={
          expanded ? 'Collapses the inline diff' : 'Expands the inline diff'
        }
        style={({ pressed }) => [
          styles.diffHeaderPressable,
          pressed && styles.diffHeaderPressed,
        ]}
      >
        <View style={styles.diffHeaderRow}>
          <Ionicons
            name="git-commit-outline"
            size={13}
            color={theme.colors.textMuted}
          />
          <Text style={styles.diffHeaderPath} numberOfLines={1}>
            {headerPath || fallbackPath || 'Changed file'}
          </Text>
          <View style={styles.diffHeaderStats}>
            <Text style={styles.diffHeaderAdd}>
              {`+${String(document.totalAdditions)}`}
            </Text>
            <Text style={styles.diffHeaderRemove}>
              {`-${String(document.totalDeletions)}`}
            </Text>
          </View>
          <Ionicons
            name={expanded ? 'chevron-up' : 'chevron-down'}
            size={14}
            color={theme.colors.textMuted}
          />
        </View>
      </Pressable>

      {expanded ? (
        <ScrollView
          style={styles.diffBody}
          nestedScrollEnabled
          keyboardShouldPersistTaps="handled"
          showsVerticalScrollIndicator
        >
          <ScrollView
            horizontal
            nestedScrollEnabled
            bounces={false}
            showsHorizontalScrollIndicator={false}
            contentContainerStyle={styles.diffBodyContent}
          >
            <View>
              {document.files.map((file) => (
                <View key={file.id}>
                  {document.files.length > 1 ? (
                    <Text style={styles.diffFileHeading} numberOfLines={1}>
                      {file.displayPath}
                    </Text>
                  ) : null}
                  {file.hunks.map((hunk, hunkIndex) => (
                    <View key={`${file.id}-hunk-${String(hunkIndex)}`}>
                      <Text style={styles.diffHunkHeader} numberOfLines={1}>
                        {hunk.header}
                      </Text>
                      {hunk.lines.map((line, lineIndex) => (
                        <DiffLineRow
                          key={`${file.id}-hunk-${String(hunkIndex)}-line-${String(lineIndex)}`}
                          line={line}
                          styles={styles}
                        />
                      ))}
                    </View>
                  ))}
                </View>
              ))}
            </View>
          </ScrollView>
        </ScrollView>
      ) : null}
    </View>
  );
}

function DiffLineRow({
  line,
  styles,
}: {
  line: UnifiedDiffLine;
  styles: ReturnType<typeof createStyles>;
}) {
  return (
    <View
      style={[
        styles.diffLineRow,
        line.kind === 'add' && styles.diffLineRowAdd,
        line.kind === 'remove' && styles.diffLineRowRemove,
        line.kind === 'meta' && styles.diffLineRowMeta,
      ]}
    >
      <Text style={styles.diffLineNumber}>{formatDiffLineNumber(line.oldLineNumber)}</Text>
      <Text style={styles.diffLineNumber}>{formatDiffLineNumber(line.newLineNumber)}</Text>
      <Text
        style={[
          styles.diffLinePrefix,
          line.kind === 'add' && styles.diffLinePrefixAdd,
          line.kind === 'remove' && styles.diffLinePrefixRemove,
        ]}
      >
        {line.prefix}
      </Text>
      <Text selectable style={styles.diffLineText}>
        {line.content || ' '}
      </Text>
    </View>
  );
}

function formatDiffLineNumber(value: number | null): string {
  return value === null ? '' : String(value);
}

const createStyles = (theme: AppTheme) =>
  StyleSheet.create({
    container: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: theme.spacing.sm,
      backgroundColor: theme.colors.toolBlockBg,
      borderLeftWidth: 2,
      borderLeftColor: theme.colors.toolBlockBorder,
      borderRadius: theme.radius.sm,
      marginVertical: theme.spacing.xs,
      paddingHorizontal: theme.spacing.sm,
      paddingVertical: theme.spacing.xs,
    },
    command: {
      flex: 1,
      ...theme.typography.mono,
      fontSize: 12,
      color: theme.colors.textPrimary,
      lineHeight: 18,
    },
    diffCard: {
      marginTop: theme.spacing.xs,
      borderRadius: theme.radius.sm,
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.borderLight,
      backgroundColor: theme.colors.bgInput,
      overflow: 'hidden',
    },
    diffHeaderPressable: {
      paddingHorizontal: theme.spacing.sm,
      paddingVertical: theme.spacing.xs + 1,
    },
    diffHeaderPressed: {
      opacity: 0.82,
    },
    diffHeaderRow: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: theme.spacing.xs,
    },
    diffHeaderPath: {
      flex: 1,
      fontFamily: theme.fonts.monoRegular,
      fontSize: 12,
      lineHeight: 16,
      color: theme.colors.textPrimary,
    },
    diffHeaderStats: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: theme.spacing.xs,
    },
    diffHeaderAdd: {
      fontFamily: theme.fonts.monoRegular,
      fontSize: 11,
      lineHeight: 16,
      color: theme.colors.statusComplete,
    },
    diffHeaderRemove: {
      fontFamily: theme.fonts.monoRegular,
      fontSize: 11,
      lineHeight: 16,
      color: theme.colors.statusError,
    },
    diffBody: {
      maxHeight: DIFF_EXPANDED_MAX_HEIGHT,
      borderTopWidth: StyleSheet.hairlineWidth,
      borderTopColor: theme.colors.borderLight,
    },
    diffBodyContent: {
      paddingBottom: theme.spacing.xs,
    },
    diffFileHeading: {
      fontFamily: theme.fonts.monoRegular,
      fontSize: 11,
      lineHeight: 16,
      color: theme.colors.textMuted,
      paddingHorizontal: theme.spacing.sm,
      paddingVertical: 3,
    },
    diffHunkHeader: {
      fontFamily: theme.fonts.monoRegular,
      fontSize: 11,
      lineHeight: 16,
      color: theme.colors.accent,
      backgroundColor: theme.colors.bgCanvasAccent,
      paddingHorizontal: theme.spacing.sm,
      paddingVertical: 2,
    },
    diffLineRow: {
      flexDirection: 'row',
      alignItems: 'flex-start',
    },
    diffLineRowAdd: {
      backgroundColor: theme.colors.successBg,
    },
    diffLineRowRemove: {
      backgroundColor: theme.colors.errorBg,
    },
    diffLineRowMeta: {
      backgroundColor: theme.colors.bgCanvasAccent,
    },
    diffLineNumber: {
      fontFamily: theme.fonts.monoRegular,
      width: 34,
      textAlign: 'right',
      color: theme.colors.textMuted,
      paddingHorizontal: 3,
      paddingVertical: 2,
      fontSize: 10,
      lineHeight: 16,
    },
    diffLinePrefix: {
      fontFamily: theme.fonts.monoRegular,
      width: 12,
      color: theme.colors.textMuted,
      paddingVertical: 2,
      fontSize: 11,
      lineHeight: 16,
    },
    diffLinePrefixAdd: {
      color: theme.colors.statusComplete,
    },
    diffLinePrefixRemove: {
      color: theme.colors.statusError,
    },
    diffLineText: {
      fontFamily: theme.fonts.monoRegular,
      color: theme.colors.textPrimary,
      paddingRight: theme.spacing.sm,
      paddingVertical: 2,
      fontSize: 11,
      lineHeight: 16,
    },
  });
