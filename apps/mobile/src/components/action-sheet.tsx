import type { ReactNode } from "react";
import { Pressable, Text } from "react-native";

import { Sheet } from "./sheet";

export interface SheetAction {
  key: string;
  label: string;
  onPress(): void;
  destructive?: boolean;
}

/**
 * A list of choices in a [`Sheet`] (Android's alerts hold three buttons at
 * most). A choice closes it; `children` go above the choices (a row of
 * reactions).
 */
export function ActionSheet({
  visible,
  title,
  actions,
  onClose,
  children,
}: {
  visible: boolean;
  title?: string;
  actions: SheetAction[];
  onClose(): void;
  children?: ReactNode;
}) {
  return (
    <Sheet visible={visible} onClose={onClose} testID="action-sheet">
      {title && (
        <Text numberOfLines={1} className="px-4 pb-2 text-center font-black text-ink-soft">
          {title}
        </Text>
      )}
      {children}
      {actions.map((action) => (
        <Pressable
          key={action.key}
          testID={`sheet-${action.key}`}
          accessibilityRole="button"
          onPress={() => {
            onClose();
            action.onPress();
          }}
          className="rounded-2xl px-4 py-3.5 active:bg-surface-2"
        >
          <Text
            className={`text-base font-black ${action.destructive ? "text-danger" : "text-ink"}`}
          >
            {action.label}
          </Text>
        </Pressable>
      ))}
    </Sheet>
  );
}
