import { Ionicons } from '@expo/vector-icons';
import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import {
  FlatList,
  Keyboard,
  Platform,
  Pressable,
  Text,
  type ListRenderItem,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
  View,
} from 'react-native';

import type { Chat } from '../api/types';
import { ChatMessage, ToolActivityGroup } from '../components/ChatMessage';
import { useAppTheme } from '../theme';
import {
  type AutoScrollState,
  CHAT_AUTO_LOAD_OLDER_TOP_THRESHOLD_PX,
  CHAT_MESSAGE_PAGE_SIZE,
  LARGE_CHAT_MESSAGE_COUNT_THRESHOLD,
  filterReasoningMessagesForEngine,
  findInlineChoiceSet,
  getInitialVisibleMessageStartIndex,
  normalizeChatMessageMatchContent,
} from './mainScreenHelpers';
import { createStyles } from './mainScreenStyles';
import { trimInheritedParentMessages } from './subAgentTranscript';
import {
  buildTranscriptDisplayItems,
  getVisibleTranscriptMessages,
  syncVisibleSubAgentStatuses,
  type TranscriptDisplayItem,
} from './transcriptMessages';

export interface ChatTranscriptViewProps {
  chat: Chat;
  parentChat: Chat | null;
  bridgeUrl: string;
  bridgeToken: string | null;
  onOpenLocalPreview?: (targetUrl: string) => void;
  showToolCalls: boolean;
  agentThreadStatusById: ReadonlyMap<string, Chat['status']>;
  scrollRef: React.RefObject<FlatList<TranscriptDisplayItem> | null>;
  inlineChoicesEnabled: boolean;
  onInlineOptionSelect: (value: string) => void;
  onPinnedAutoScroll: (animated?: boolean) => void;
  onJumpToLatest: () => void;
  onScrollInteractionStart: () => void;
  autoScrollStateRef: React.MutableRefObject<AutoScrollState>;
  bottomInset: number;
  // Live, in-flight assistant reply for the CURRENTLY selected thread. Rendered
  // as a trailing bubble only while the turn is running and before the persisted
  // agentMessage lands.
  streamingText: string | null;
  // In-chat message search. `searchQuery` is the (debounced) case-insensitive
  // substring; matched message blocks are highlighted and the active match is
  // scrolled into view. The active match index is owned by the parent find bar;
  // this view reports the total match count back via `onSearchMatchCountChange`.
  searchQuery: string;
  searchActiveMatchIndex: number;
  onSearchMatchCountChange: (count: number) => void;
}

const STREAMING_TAIL_KEY = 'streaming-tail';

type TranscriptMessage = Chat['messages'][number];

/**
 * Computes the indices (within `messages`) whose materialized text contains the
 * query as a case-insensitive substring. Synthetic user attachment lines are
 * stripped first so `[file: …]` markers don't produce confusing matches.
 */
function findTranscriptSearchMatchIndices(
  messages: TranscriptMessage[],
  query: string
): number[] {
  const normalizedQuery = query.trim().toLowerCase();
  if (!normalizedQuery) {
    return [];
  }

  const matches: number[] = [];
  for (let index = 0; index < messages.length; index += 1) {
    const haystack = normalizeChatMessageMatchContent(messages[index]?.content ?? '').toLowerCase();
    if (haystack.includes(normalizedQuery)) {
      matches.push(index);
    }
  }
  return matches;
}

export const ChatTranscriptView = memo(function ChatTranscriptView({
  chat,
  parentChat,
  bridgeUrl,
  bridgeToken,
  onOpenLocalPreview,
  showToolCalls,
  agentThreadStatusById,
  scrollRef,
  inlineChoicesEnabled,
  onInlineOptionSelect,
  onPinnedAutoScroll,
  onJumpToLatest,
  onScrollInteractionStart,
  autoScrollStateRef,
  bottomInset,
  streamingText,
  searchQuery,
  searchActiveMatchIndex,
  onSearchMatchCountChange,
}: ChatTranscriptViewProps) {
  const theme = useAppTheme();
  const styles = useMemo(() => createStyles(theme), [theme]);
  const [showJumpToLatest, setShowJumpToLatest] = useState(false);
  const showJumpToLatestRef = useRef(false);
  const contentHeightRef = useRef(0);
  const viewportHeightRef = useRef(0);
  const scrollOffsetYRef = useRef(0);
  const previousScrollOffsetYRef = useRef(0);
  const scrollingTowardOlderMessagesRef = useRef(false);
  const autoLoadOlderCheckpointRef = useRef<number | null>(null);
  const visibleMessageCountRef = useRef(0);

  const transcriptView = useMemo(() => {
    const childVisibleMessages = getVisibleTranscriptMessages(
      filterReasoningMessagesForEngine(chat.messages, chat.engine),
      showToolCalls
    );
    if (!chat.parentThreadId || !parentChat) {
      return {
        messages: childVisibleMessages,
        hiddenInheritedMessageCount: 0,
      };
    }

    const parentVisibleMessages = getVisibleTranscriptMessages(
      filterReasoningMessagesForEngine(parentChat.messages, parentChat.engine),
      showToolCalls
    );
    return trimInheritedParentMessages(parentVisibleMessages, childVisibleMessages, chat.id);
  }, [chat.messages, chat.parentThreadId, parentChat, showToolCalls]);
  const visibleMessages = useMemo(
    () => syncVisibleSubAgentStatuses(transcriptView.messages, agentThreadStatusById),
    [agentThreadStatusById, transcriptView.messages]
  );
  // In-chat search matches resolved against the full (non-paginated) visible
  // message list, so a match can live in an older page that isn't mounted yet.
  // We track matched message ids (stable across pagination) plus the index of
  // each match in `visibleMessages` so we can expand the window when navigating.
  const searchMatches = useMemo(() => {
    const indices = findTranscriptSearchMatchIndices(visibleMessages, searchQuery);
    return indices.map((index) => ({
      index,
      messageId: visibleMessages[index]?.id ?? '',
    }));
  }, [searchQuery, visibleMessages]);
  const matchedMessageIds = useMemo(
    () => new Set(searchMatches.map((match) => match.messageId)),
    [searchMatches]
  );
  const activeMatch = useMemo(
    () =>
      searchMatches.length > 0
        ? searchMatches[
            Math.min(Math.max(searchActiveMatchIndex, 0), searchMatches.length - 1)
          ]
        : null,
    [searchActiveMatchIndex, searchMatches]
  );
  const activeMatchMessageId = activeMatch?.messageId ?? null;
  const activeMatchSourceIndex = activeMatch?.index ?? null;
  useEffect(() => {
    onSearchMatchCountChange(searchMatches.length);
  }, [onSearchMatchCountChange, searchMatches.length]);

  const [visibleStartIndex, setVisibleStartIndex] = useState(() =>
    getInitialVisibleMessageStartIndex(visibleMessages.length)
  );
  const paginatedMessages = useMemo(
    () => visibleMessages.slice(visibleStartIndex),
    [visibleMessages, visibleStartIndex]
  );
  const paginatedTranscriptItems = useMemo(
    () => buildTranscriptDisplayItems(paginatedMessages),
    [paginatedMessages]
  );
  const displayMessages = useMemo(
    () => [...paginatedTranscriptItems].reverse(),
    [paginatedTranscriptItems]
  );
  const inlineChoiceSet = useMemo(
    () => (inlineChoicesEnabled ? findInlineChoiceSet(paginatedMessages) : null),
    [inlineChoicesEnabled, paginatedMessages]
  );
  useEffect(() => {
    visibleMessageCountRef.current = visibleMessages.length;
  }, [visibleMessages.length]);

  useEffect(() => {
    setVisibleStartIndex(getInitialVisibleMessageStartIndex(visibleMessageCountRef.current));
  }, [chat.id, showToolCalls]);

  useEffect(() => {
    setVisibleStartIndex((current) => {
      const maxStartIndex = getInitialVisibleMessageStartIndex(visibleMessages.length);
      return current > maxStartIndex ? maxStartIndex : current;
    });
  }, [visibleMessages.length]);

  const loadOlderMessages = useCallback(() => {
    setVisibleStartIndex((current) =>
      Math.max(0, current - CHAT_MESSAGE_PAGE_SIZE)
    );
  }, []);

  const maybeAutoLoadOlderMessages = useCallback(
    (allowShortContentLoad = false) => {
      if (visibleStartIndex <= 0) {
        return;
      }

      const viewportHeight = viewportHeightRef.current;
      if (viewportHeight <= 0) {
        return;
      }

      const maxOffsetY = Math.max(contentHeightRef.current - viewportHeight, 0);
      const distanceFromOlderEdge = Math.max(0, maxOffsetY - scrollOffsetYRef.current);
      const contentNeedsMoreToScroll = maxOffsetY <= CHAT_AUTO_LOAD_OLDER_TOP_THRESHOLD_PX;
      const reachedOlderEdge = distanceFromOlderEdge <= CHAT_AUTO_LOAD_OLDER_TOP_THRESHOLD_PX;
      if (!contentNeedsMoreToScroll && !reachedOlderEdge) {
        return;
      }

      if (
        !scrollingTowardOlderMessagesRef.current &&
        !(allowShortContentLoad && contentNeedsMoreToScroll)
      ) {
        return;
      }

      if (autoLoadOlderCheckpointRef.current === visibleStartIndex) {
        return;
      }

      autoLoadOlderCheckpointRef.current = visibleStartIndex;
      loadOlderMessages();
    },
    [loadOlderMessages, visibleStartIndex]
  );

  const handleScroll = useCallback(
    (event: NativeSyntheticEvent<NativeScrollEvent>) => {
      const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
      const nextOffsetY = Math.max(contentOffset.y, 0);
      contentHeightRef.current = contentSize.height;
      viewportHeightRef.current = layoutMeasurement.height;
      scrollOffsetYRef.current = nextOffsetY;
      scrollingTowardOlderMessagesRef.current =
        nextOffsetY > previousScrollOffsetYRef.current + 1;
      previousScrollOffsetYRef.current = nextOffsetY;

      const distanceFromBottom = contentOffset.y;
      const shouldStickToBottom = distanceFromBottom <= theme.spacing.xl * 2;
      autoScrollStateRef.current.shouldStickToBottom = shouldStickToBottom;
      const nextShowJumpToLatest = !shouldStickToBottom;
      if (showJumpToLatestRef.current !== nextShowJumpToLatest) {
        showJumpToLatestRef.current = nextShowJumpToLatest;
        setShowJumpToLatest(nextShowJumpToLatest);
      }
      maybeAutoLoadOlderMessages(false);
    },
    [autoScrollStateRef, maybeAutoLoadOlderMessages, theme.spacing.xl]
  );

  useEffect(() => {
    autoScrollStateRef.current.shouldStickToBottom = true;
    autoScrollStateRef.current.isUserInteracting = false;
    autoScrollStateRef.current.isMomentumScrolling = false;
    showJumpToLatestRef.current = false;
    setShowJumpToLatest(false);
    contentHeightRef.current = 0;
    viewportHeightRef.current = 0;
    scrollOffsetYRef.current = 0;
    previousScrollOffsetYRef.current = 0;
    scrollingTowardOlderMessagesRef.current = false;
    autoLoadOlderCheckpointRef.current = null;
  }, [autoScrollStateRef, chat.id]);
  const messageListContentStyle = useMemo(
    () =>
      Platform.OS === 'android'
        ? [styles.messageListContent, { paddingTop: bottomInset }]
        : [styles.messageListContent, { paddingBottom: bottomInset }],
    [bottomInset, styles.messageListContent]
  );
  const liveTurnActive = chat.status === 'running';
  // The most recent persisted assistant reply, used to suppress the live bubble
  // the instant the real agentMessage lands (avoids a duplicate-text flash).
  const lastAssistantText = useMemo(() => {
    for (let index = visibleMessages.length - 1; index >= 0; index -= 1) {
      const candidate = visibleMessages[index];
      if (candidate.role === 'assistant') {
        return candidate.content.trim();
      }
    }
    return '';
  }, [visibleMessages]);
  const streamingTail = streamingText?.trim() ?? '';
  // Only show the streaming bubble for a running turn, when there is streamed
  // text, and while that text isn't already the latest persisted assistant
  // message (the persisted reply renders through the normal path).
  const showStreamingTail =
    liveTurnActive && streamingTail.length > 0 && streamingTail !== lastAssistantText;
  // Build a stable synthetic assistant item so the inverted list can render it as
  // the trailing (newest) bubble. The synthetic ChatMessage is never persisted to
  // chat.messages; it only lives in the rendered list with a stable renderKey so
  // FlatList updates it in place instead of remounting on every token.
  const streamingTailItem = useMemo<TranscriptDisplayItem | null>(
    () =>
      showStreamingTail
        ? {
            kind: 'message',
            renderKey: STREAMING_TAIL_KEY,
            message: {
              id: STREAMING_TAIL_KEY,
              role: 'assistant',
              content: streamingTail,
              createdAt: '',
            },
          }
        : null,
    [showStreamingTail, streamingTail]
  );
  // Prepend (inverted list → newest first) without mutating displayMessages.
  const renderedDisplayMessages = useMemo(
    () => (streamingTailItem ? [streamingTailItem, ...displayMessages] : displayMessages),
    [displayMessages, streamingTailItem]
  );
  // Mirror the rendered list in a ref so the scroll-to-match effect can resolve
  // the target cell without re-running on every streamed token.
  const renderedDisplayMessagesRef = useRef(renderedDisplayMessages);
  renderedDisplayMessagesRef.current = renderedDisplayMessages;
  // Re-render the list (and the in-place streaming cell) on status changes and on
  // every streamed token, without changing the identity of any other cell. The
  // search query + active match are folded in so highlight tints repaint.
  const listExtraData = useMemo(
    () => ({
      status: chat.status,
      streamingTail: showStreamingTail ? streamingTail : null,
      searchQuery,
      activeMatchMessageId,
      matchCount: searchMatches.length,
    }),
    [activeMatchMessageId, chat.status, searchMatches.length, searchQuery, showStreamingTail, streamingTail]
  );
  // When the active match lives in an older, not-yet-paginated page, expand the
  // window so the matched cell mounts before we try to scroll to it.
  useEffect(() => {
    if (activeMatchSourceIndex === null) {
      return;
    }
    setVisibleStartIndex((current) =>
      activeMatchSourceIndex < current ? activeMatchSourceIndex : current
    );
  }, [activeMatchSourceIndex]);
  // Scroll the active match into view. The list is inverted, so we locate the
  // matched cell within the rendered list (read from a ref to avoid re-running
  // on every streamed token) and scrollToIndex onto it. Re-runs when the active
  // match changes or after the window expands to mount an older match.
  useEffect(() => {
    if (!activeMatchMessageId) {
      return;
    }
    const targetIndex = renderedDisplayMessagesRef.current.findIndex(
      (item) => item.kind === 'message' && item.message.id === activeMatchMessageId
    );
    if (targetIndex < 0) {
      return;
    }
    // Pin the active match toward the viewport center and stop bottom-stick from
    // yanking the list back down while the user is navigating matches.
    autoScrollStateRef.current.shouldStickToBottom = false;
    const handle = requestAnimationFrame(() => {
      scrollRef.current?.scrollToIndex({
        index: targetIndex,
        animated: true,
        viewPosition: 0.5,
      });
    });
    return () => cancelAnimationFrame(handle);
  }, [
    activeMatchMessageId,
    autoScrollStateRef,
    scrollRef,
    searchActiveMatchIndex,
    visibleStartIndex,
  ]);
  const isLargeChat = visibleMessages.length >= LARGE_CHAT_MESSAGE_COUNT_THRESHOLD;
  const keyExtractor = useCallback(
    (item: TranscriptDisplayItem) => (item.kind === 'message' ? item.renderKey : item.id),
    []
  );
  const renderMessageItem = useCallback<ListRenderItem<TranscriptDisplayItem>>(
    ({ item }) => {
      if (item.kind === 'toolGroup') {
        return (
          <View style={styles.chatMessageBlock}>
            <ToolActivityGroup
              messages={item.messages}
              engine={chat.engine}
              bridgeUrl={bridgeUrl}
              bridgeToken={bridgeToken}
              liveTurnActive={liveTurnActive}
            />
          </View>
        );
      }

      const msg = item.message;
      if (item.renderKey === STREAMING_TAIL_KEY) {
        // Lightweight live bubble: a plain Text styled like assistant body copy.
        // Deliberately not routed through ChatMessage (no markdown remount churn
        // on every token, and ChatMessage.tsx is out of scope to edit).
        return (
          <View style={styles.chatMessageBlock}>
            <Text style={styles.streamingAssistantText}>{msg.content}</Text>
          </View>
        );
      }
      const showInlineChoices = inlineChoiceSet?.messageId === msg.id;
      const isSearchMatch = matchedMessageIds.has(msg.id);
      const isActiveSearchMatch = activeMatchMessageId === msg.id;
      return (
        <View
          style={[
            styles.chatMessageBlock,
            isSearchMatch && styles.searchMatchBlock,
            isActiveSearchMatch && styles.searchMatchBlockActive,
          ]}
        >
          <ChatMessage
            message={msg}
            engine={chat.engine}
            bridgeUrl={bridgeUrl}
            bridgeToken={bridgeToken}
            onOpenLocalPreview={onOpenLocalPreview}
          />
          {showInlineChoices ? (
            <View style={styles.inlineChoiceOptions}>
              {inlineChoiceSet.options.map((option, index) => (
                <Pressable
                  key={`${msg.id}-${index}-${option.label}`}
                  style={({ pressed }) => [
                    styles.inlineChoiceOptionButton,
                    pressed && styles.inlineChoiceOptionButtonPressed,
                  ]}
                  onPress={() => onInlineOptionSelect(option.label)}
                >
                  <View style={styles.inlineChoiceOptionRow}>
                    <Text style={styles.inlineChoiceOptionIndex}>{`${String(index + 1)}.`}</Text>
                    <Text style={styles.inlineChoiceOptionLabel}>{option.label}</Text>
                  </View>
                  {option.description.trim() ? (
                    <Text style={styles.inlineChoiceOptionDescription}>
                      {option.description}
                    </Text>
                  ) : null}
                </Pressable>
              ))}
              <Text style={styles.inlineChoiceHint}>
                Tap an option to fill the reply box.
              </Text>
            </View>
          ) : null}
        </View>
      );
    },
    [
      activeMatchMessageId,
      bridgeToken,
      bridgeUrl,
      chat.engine,
      chat.status,
      inlineChoiceSet,
      liveTurnActive,
      matchedMessageIds,
      onInlineOptionSelect,
      onOpenLocalPreview,
    ]
  );

  return (
    <View style={styles.messageListShell}>
      <FlatList
        key={chat.id}
        ref={scrollRef}
        data={renderedDisplayMessages}
        extraData={listExtraData}
        keyExtractor={keyExtractor}
        renderItem={renderMessageItem}
        style={styles.messageList}
        contentContainerStyle={messageListContentStyle}
        maintainVisibleContentPosition={{ minIndexForVisible: 0 }}
        inverted
        showsVerticalScrollIndicator={false}
        keyboardDismissMode={Platform.OS === 'ios' ? 'interactive' : 'on-drag'}
        keyboardShouldPersistTaps="handled"
        onScrollBeginDrag={() => {
          onScrollInteractionStart();
          Keyboard.dismiss();
          autoScrollStateRef.current.isUserInteracting = true;
          autoScrollStateRef.current.isMomentumScrolling = false;
          autoScrollStateRef.current.shouldStickToBottom = false;
        }}
        onScrollEndDrag={() => {
          if (!autoScrollStateRef.current.isMomentumScrolling) {
            autoScrollStateRef.current.isUserInteracting = false;
          }
        }}
        onMomentumScrollBegin={() => {
          autoScrollStateRef.current.isMomentumScrolling = true;
        }}
        onMomentumScrollEnd={() => {
          autoScrollStateRef.current.isUserInteracting = false;
          autoScrollStateRef.current.isMomentumScrolling = false;
        }}
        onScroll={handleScroll}
        scrollEventThrottle={32}
        onLayout={(event) => {
          viewportHeightRef.current = event.nativeEvent.layout.height;
          maybeAutoLoadOlderMessages(true);
        }}
        onContentSizeChange={(_width, height) => {
          contentHeightRef.current = height;
          onPinnedAutoScroll(false);
          maybeAutoLoadOlderMessages(true);
        }}
        initialNumToRender={Math.min(renderedDisplayMessages.length, isLargeChat ? 18 : 16)}
        maxToRenderPerBatch={Math.min(renderedDisplayMessages.length, isLargeChat ? 12 : 10)}
        updateCellsBatchingPeriod={isLargeChat ? 32 : undefined}
        windowSize={isLargeChat ? 13 : 11}
        removeClippedSubviews={false}
        onScrollToIndexFailed={(info) => {
          // The matched cell wasn't measured yet (off-window). Nudge the list to
          // an estimated offset, then retry the precise scroll next frame.
          scrollRef.current?.scrollToOffset({
            offset: info.averageItemLength * info.index,
            animated: false,
          });
          requestAnimationFrame(() => {
            scrollRef.current?.scrollToIndex({
              index: info.index,
              animated: true,
              viewPosition: 0.5,
            });
          });
        }}
      />
      {showJumpToLatest ? (
        <Pressable
          onPress={() => {
            autoScrollStateRef.current.shouldStickToBottom = true;
            autoScrollStateRef.current.isUserInteracting = false;
            autoScrollStateRef.current.isMomentumScrolling = false;
            showJumpToLatestRef.current = false;
            setShowJumpToLatest(false);
            onJumpToLatest();
          }}
          style={({ pressed }) => [
            styles.jumpToLatestButton,
            { bottom: bottomInset + theme.spacing.xs },
            pressed && styles.jumpToLatestButtonPressed,
          ]}
        >
          <Ionicons
            name="arrow-down"
            size={14}
            color={theme.colors.textPrimary}
          />
        </Pressable>
      ) : null}
    </View>
  );
}, areChatTranscriptViewPropsEqual);

function areChatTranscriptViewPropsEqual(previous: ChatTranscriptViewProps, next: ChatTranscriptViewProps): boolean {
  return (
    areChatsEquivalentForTranscript(previous.chat, next.chat) &&
    areChatsEquivalentForTranscript(previous.parentChat, next.parentChat) &&
    previous.bridgeUrl === next.bridgeUrl &&
    previous.bridgeToken === next.bridgeToken &&
    previous.onOpenLocalPreview === next.onOpenLocalPreview &&
    previous.showToolCalls === next.showToolCalls &&
    previous.agentThreadStatusById === next.agentThreadStatusById &&
    previous.scrollRef === next.scrollRef &&
    previous.inlineChoicesEnabled === next.inlineChoicesEnabled &&
    previous.onInlineOptionSelect === next.onInlineOptionSelect &&
    previous.onPinnedAutoScroll === next.onPinnedAutoScroll &&
    previous.onJumpToLatest === next.onJumpToLatest &&
    previous.onScrollInteractionStart === next.onScrollInteractionStart &&
    previous.autoScrollStateRef === next.autoScrollStateRef &&
    previous.bottomInset === next.bottomInset &&
    previous.streamingText === next.streamingText &&
    previous.searchQuery === next.searchQuery &&
    previous.searchActiveMatchIndex === next.searchActiveMatchIndex &&
    previous.onSearchMatchCountChange === next.onSearchMatchCountChange
  );
}

function areChatsEquivalentForTranscript(
  previous: Chat | null,
  next: Chat | null
): boolean {
  if (previous === next) {
    return true;
  }
  if (!previous || !next) {
    return previous === next;
  }

  return (
    previous.id === next.id &&
    previous.parentThreadId === next.parentThreadId &&
    previous.engine === next.engine &&
    previous.status === next.status &&
    previous.messages === next.messages
  );
}
