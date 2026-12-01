/** Shared chat constants (Assistant dock + Label chat in Data Processing). */

/** Thinking depths, identical options in every chat surface. */
export const THINKING_LEVELS: Array<{ value: string; label: string }> = [
  { value: "", label: "Instant" },
  { value: "low", label: "Think: Low" },
  { value: "high", label: "Think: High" },
  { value: "max", label: "Think: Max" },
];

/** Label chat stores its own depth under this localStorage key. */
export const LABEL_CHAT_THINKING_KEY = "coach.labelChatThinking";

/** Assistant profile the label chat converses with. */
export const LABEL_CHAT_PROFILE_ID = "data";
