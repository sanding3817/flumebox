import { dismissToast, toastItems } from "../state";

export function ToastContainer() {
  const items = toastItems.value;
  if (items.length === 0) return null;
  return (
    <div
      style={{
        position: "fixed",
        right: "14px",
        bottom: "42px",
        display: "flex",
        flexDirection: "column",
        gap: "6px",
        zIndex: 9999,
        pointerEvents: "none",
      }}
    >
      {items.map((item) => (
        <div
          key={item.id}
          onClick={() => dismissToast(item.id)}
          style={{
            pointerEvents: "auto",
            padding: "8px 12px",
            borderRadius: "6px",
            fontSize: "12px",
            background: "var(--surface-3)",
            color:
              item.kind === "err"
                ? "var(--danger)"
                : item.kind === "ok"
                  ? "var(--ok)"
                  : "var(--text)",
            border: "1px solid var(--border-hi)",
            boxShadow: "0 4px 16px rgba(0, 0, 0, 0.35)",
            cursor: "pointer",
            maxWidth: "360px",
          }}
        >
          {item.message}
        </div>
      ))}
    </div>
  );
}
