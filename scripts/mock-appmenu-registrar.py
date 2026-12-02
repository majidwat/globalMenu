#!/usr/bin/python3
"""Hold the canonical AppMenu registrar name so LibreOffice exports its GTK menu."""

from gi.repository import Gio, GLib

connection = Gio.bus_get_sync(Gio.BusType.SESSION, None)
reply = connection.call_sync(
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
    "RequestName",
    GLib.Variant("(su)", ("com.canonical.AppMenu.Registrar", 0)),
    GLib.VariantType.new("(u)"),
    Gio.DBusCallFlags.NONE,
    -1,
    None,
)
result = reply.unpack()[0]
if result not in (1, 4):
    raise SystemExit(f"Could not own AppMenu registrar name (RequestName={result})")

print("Mock AppMenu registrar name is owned; waiting for LibreOffice.", flush=True)
GLib.MainLoop().run()
