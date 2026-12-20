import { NavLink, useLocation } from "react-router";
import { Search, PackageCheck } from "lucide-react";
import appLogo from "../../src-tauri/icons/nxc-app.svg";

export default function Sidebar() {
  const { search } = useLocation();
  return (
    <aside className="shrink-0 bg-sidebar lg:w-64">
      <div className="sticky top-10 bg-sidebar p-3 lg:h-[calc(100vh-2.5rem)] lg:p-6">
        <div className="hidden items-center gap-3 lg:flex">
          <div className="flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-xl bg-white p-1 shadow-sm">
            <img
              src={appLogo}
              alt=""
              aria-hidden="true"
              className="size-full object-contain"
            />
          </div>
          <div>
            <p className="font-semibold tracking-tight">NXC LOUNGE</p>
            <p className="text-xs text-muted-foreground">
              NixOS向けアプリストア
            </p>
          </div>
        </div>

        <nav
          aria-label="App Store"
          className="flex gap-1 lg:mt-8 lg:flex-col lg:gap-2"
        >
          {(
            [
              ["/discover", "アプリを探す", Search],
              ["/installed", "インストール済み", PackageCheck],
            ] as const
          ).map(([path, label, Icon]) => (
            <NavLink
              key={path}
              to={path + search}
              className="flex items-center gap-2 rounded-lg px-3 py-2.5 text-sm font-semibold hover:bg-sidebar-accent aria-[current=page]:bg-sidebar-accent aria-[current=page]:text-sidebar-accent-foreground"
            >
              <Icon className="size-4 text-primary" />
              {label}
            </NavLink>
          ))}
        </nav>
      </div>
    </aside>
  );
}
