import type { CSSProperties, ReactNode } from "react";

export interface BulleProps {
  as?: "aside" | "main" | "nav" | "section";
  className?: string;
  style?: CSSProperties;
  children: ReactNode;
  "aria-label"?: string;
}

/** Common isolated container: what stacks inside stays inside. */
export function Bulle({ as: Tag = "section", className = "", style, children, "aria-label": label }: BulleProps) {
  return (
    <Tag className={`sion-bulle ${className}`} aria-label={label} style={{ isolation: "isolate", ...style }}>
      {children}
    </Tag>
  );
}
