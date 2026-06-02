import { Ionicons } from '@expo/vector-icons';
import { BlurView } from 'expo-blur';
import { useMemo } from 'react';
import { StyleSheet, Text, View } from 'react-native';

import { LoadingGlyph } from './LoadingGlyph';
import { useAppTheme, type AppTheme } from '../theme';

export type ActivityTone = 'running' | 'complete' | 'error' | 'idle';

interface ActivityBarProps {
  title: string;
  detail?: string | null;
  tone: ActivityTone;
}

const ICON_BY_TONE: Record<ActivityTone, keyof typeof Ionicons.glyphMap> = {
  running: 'sparkles-outline',
  complete: 'checkmark-circle-outline',
  error: 'close-circle-outline',
  idle: 'ellipse-outline',
};

export function ActivityBar({ title, detail, tone }: ActivityBarProps) {
  const theme = useAppTheme();
  const styles = useMemo(() => createStyles(theme), [theme]);
  const colorByTone: Record<ActivityTone, string> = {
    running: theme.colors.statusRunning,
    complete: theme.colors.statusComplete,
    error: theme.colors.statusError,
    idle: theme.colors.statusIdle,
  };
  const color = colorByTone[tone];
  const normalizedDetail = detail?.trim() ?? '';
  const hasDetail = normalizedDetail.length > 0;
  const normalizedTitle = title.trim();
  const titleText = normalizedTitle || title;
  const singleLineText = titleText;

  const statusByTone: Record<ActivityTone, string> = {
    running: 'Working',
    complete: 'Turn completed',
    error: 'Turn failed',
    idle: 'Idle',
  };
  const statusLabel = statusByTone[tone];
  const accessibilityLabel = hasDetail
    ? `${statusLabel}: ${normalizedDetail}`
    : `${statusLabel}: ${titleText}`;

  return (
    <BlurView
      intensity={42}
      tint={theme.activityBarTint}
      blurMethod="dimezisBlurViewSdk31Plus"
      style={styles.container}
      accessibilityRole="text"
      accessibilityLabel={accessibilityLabel}
      accessibilityLiveRegion="polite"
    >
      <View
        style={[
          styles.content,
          hasDetail && tone !== 'running' ? styles.contentExpanded : null,
        ]}
      >
        <View
          style={[
            styles.iconWrap,
            hasDetail && tone !== 'running' ? styles.iconWrapExpanded : null,
          ]}
        >
          {tone === 'running' ? (
            <LoadingGlyph color={color} variant="bars" size="small" />
          ) : (
            <Ionicons name={ICON_BY_TONE[tone]} size={13} color={color} />
          )}
        </View>
        {hasDetail && tone !== 'running' ? (
          <View style={styles.textColumn}>
            <Text style={styles.titleText} numberOfLines={1}>
              {titleText}
            </Text>
            <Text
              style={styles.detailText}
              numberOfLines={tone === 'error' ? 4 : 1}
            >
              {normalizedDetail}
            </Text>
          </View>
        ) : hasDetail ? (
          <Text
            style={styles.summaryText}
            numberOfLines={tone === 'error' ? 4 : 1}
          >
            {normalizedDetail}
          </Text>
        ) : (
          <Text style={styles.titleText} numberOfLines={1}>
            {singleLineText}
          </Text>
        )}
      </View>
    </BlurView>
  );
}

const createStyles = (theme: AppTheme) =>
  StyleSheet.create({
    container: {
      borderRadius: 10,
      overflow: 'hidden',
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.borderLight,
      backgroundColor: theme.colors.bgCanvasAccent,
      marginHorizontal: theme.spacing.lg,
      marginBottom: theme.spacing.xs / 2,
    },
    content: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: theme.spacing.xs,
      paddingHorizontal: theme.spacing.sm + 2,
      paddingVertical: 3,
    },
    contentExpanded: {
      alignItems: 'flex-start',
      paddingVertical: 5,
    },
    iconWrap: {
      width: 14,
      alignItems: 'center',
      justifyContent: 'center',
    },
    iconWrapExpanded: {
      paddingTop: 1,
    },
    textColumn: {
      flex: 1,
      minWidth: 0,
    },
    titleText: {
      ...theme.typography.caption,
      fontSize: 11,
      lineHeight: 15,
      fontWeight: '600',
      color: theme.colors.textPrimary,
      flex: 1,
    },
    detailText: {
      ...theme.typography.caption,
      fontSize: 11,
      lineHeight: 14,
      fontWeight: '500',
      color: theme.colors.textMuted,
    },
    summaryText: {
      ...theme.typography.caption,
      fontSize: 11,
      lineHeight: 14,
      fontWeight: '600',
      color: theme.colors.textPrimary,
      flex: 1,
    },
  });
