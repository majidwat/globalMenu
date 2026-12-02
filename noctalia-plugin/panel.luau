--!nonstrict
-- Native application menu panel. All menu data and actions come from the daemon;
-- the plugin never invents menu items or keyboard shortcuts.

local snapshot = noctalia.state.get("globalmenu.snapshot")
local errorMessage = noctalia.state.get("globalmenu.error")
local expanded = {}
local pendingSubmenus = {}
local iconPathCache = {}
local snapshotGeneration = 0
local render

local function responseSnapshot(response)
  if response and response.result == "menu_snapshot" and response.data then
    return response.data.snapshot
  end
  return nil
end

local function responseError(response)
  if response and response.result == "error" and response.data then
    return response.data.message or response.data.code or "Global Menu request failed."
  end
  return nil
end

local function focusedWindowFromResponse(response)
  if response and response.result == "focused_window" and response.data then
    return response.data.window
  end
  return nil
end

local function hasNoFocusedWindow(response)
  return response
    and response.result == "focused_window"
    and response.data ~= nil
    and response.data.window == nil
end

local function runClient(args, onSuccess, onFailure)
  local function fail(message)
    errorMessage = message
    noctalia.state.set("globalmenu.error", message)
    if onFailure then
      onFailure()
    end
    render()
  end

  local accepted = noctalia.runAsync(args, function(result)
    if result.exitCode ~= 0 then
      fail(result.stderr ~= "" and result.stderr or "Global Menu command failed.")
      return
    end
    if result.stdoutTruncated then
      fail("Global Menu response was truncated.")
      return
    end
    local value, decodeError = noctalia.json.decode(result.stdout)
    if value == nil then
      fail(decodeError or "Invalid Global Menu response.")
      return
    end
    local daemonError = responseError(value)
    if daemonError then
      fail(daemonError)
      return
    end
    errorMessage = nil
    noctalia.state.set("globalmenu.error", nil)
    onSuccess(value)
  end, 6000)
  if not accepted then
    fail("Could not start globalmenuctl. Check the daemon and PATH.")
  end
end

local function refresh()
  snapshotGeneration += 1
  local generation = snapshotGeneration
  pendingSubmenus = {}
  runClient({ "globalmenuctl", "snapshot" }, function(value)
    if generation ~= snapshotGeneration then
      return
    end
    if snapshot ~= nil and snapshot.window_id ~= value.window_id then
      expanded = {}
    end
    snapshot = value
    noctalia.state.set("globalmenu.snapshot", value)
    render()
  end)
end

local function activate(item)
  if snapshot == nil or snapshot.window_id == nil then
    return
  end
  runClient({ "globalmenuctl", "activate", snapshot.window_id, item.id }, function(_value)
    refresh()
  end)
end

local function openSubmenu(item)
  if snapshot == nil or snapshot.window_id == nil then
    return
  end
  if pendingSubmenus[item.id] then
    return
  end
  local requestedWindowId = snapshot.window_id
  local requestedGeneration = snapshotGeneration
  pendingSubmenus[item.id] = true
  render()
  runClient(
    { "globalmenuctl", "submenu", requestedWindowId, item.id },
    function(response)
      pendingSubmenus[item.id] = nil
      if snapshot == nil
        or snapshot.window_id ~= requestedWindowId
        or snapshotGeneration ~= requestedGeneration
      then
        return
      end
      local menu = responseSnapshot(response)
      if menu ~= nil then
        snapshotGeneration += 1
        snapshot.menu = response
        expanded[item.id] = true
        noctalia.state.set("globalmenu.snapshot", snapshot)
        render()
      end
    end,
    function()
      pendingSubmenus[item.id] = nil
    end
  )
end

local function closeSubmenu(item)
  if snapshot == nil or snapshot.window_id == nil then
    expanded[item.id] = nil
    render()
    return
  end
  if pendingSubmenus[item.id] then
    return
  end
  local requestedWindowId = snapshot.window_id
  local requestedGeneration = snapshotGeneration
  pendingSubmenus[item.id] = true
  expanded[item.id] = nil
  render()
  runClient(
    { "globalmenuctl", "close-submenu", requestedWindowId, item.id },
    function(response)
      pendingSubmenus[item.id] = nil
      if snapshot == nil
        or snapshot.window_id ~= requestedWindowId
        or snapshotGeneration ~= requestedGeneration
      then
        render()
        return
      end
      local menu = responseSnapshot(response)
      if menu ~= nil then
        snapshotGeneration += 1
        snapshot.menu = response
        noctalia.state.set("globalmenu.snapshot", snapshot)
      end
      render()
    end,
    function()
      pendingSubmenus[item.id] = nil
    end
  )
end

local function toggleMark(item)
  if item.toggle and item.toggle.check and item.toggle.check.checked then
    return "☑ "
  end
  if item.toggle and item.toggle.radio and item.toggle.radio.checked then
    return "◉ "
  end
  if item.toggle and item.toggle.check then
    return "☐ "
  end
  if item.toggle and item.toggle.radio then
    return "○ "
  end
  return ""
end

local function nativeIconPath(item)
  local icon = item.icon
  if icon == nil then
    return nil
  end

  local iconName = icon.name
  if type(iconName) == "string" and iconName ~= "" then
    local themePath = noctalia.appIconPath(iconName, 18)
    if themePath ~= nil and themePath ~= "" then
      return themePath
    end
  end

  local bytes = icon.data
  if type(bytes) ~= "table" or #bytes < 8 or #bytes > 256 * 1024 then
    return nil
  end
  -- DBusMenu icon-data is a PNG byte array. Reject other payloads rather than
  -- writing arbitrary binary data into the plugin's persistent data directory.
  if bytes[1] ~= 137 or bytes[2] ~= 80 or bytes[3] ~= 78 or bytes[4] ~= 71
    or bytes[5] ~= 13 or bytes[6] ~= 10 or bytes[7] ~= 26 or bytes[8] ~= 10
  then
    return nil
  end

  local hash = 2166136261
  for _, byte in ipairs(bytes) do
    if type(byte) ~= "number" or byte < 0 or byte > 255 or byte % 1 ~= 0 then
      return nil
    end
    hash = (hash * 33 + byte) % 4294967296
  end
  local signature = tostring(#bytes) .. "-" .. string.format("%08x", hash)
  local cached = iconPathCache[item.id]
  if cached ~= nil and cached.signature == signature and noctalia.fileExists(cached.path) then
    return cached.path
  end

  local dataDir = noctalia.pluginDataDir()
  if dataDir == nil or dataDir == "" then
    return nil
  end
  local iconDir = dataDir .. "/menu-icons"
  if not noctalia.mkdirAll(iconDir) then
    return nil
  end
  local iconPath = iconDir .. "/" .. signature .. ".png"
  if not noctalia.fileExists(iconPath) then
    local chunks = {}
    for index, byte in ipairs(bytes) do
      chunks[index] = string.char(byte)
    end
    if not noctalia.writeFile(iconPath, table.concat(chunks)) then
      return nil
    end
  end
  iconPathCache[item.id] = { signature = signature, path = iconPath }
  return iconPath
end

local function withNativeIcon(item, content)
  local iconPath = nativeIconPath(item)
  if iconPath ~= nil then
    return ui.row({ align = "center", gap = 8 }, {
      ui.image({ path = iconPath, width = 18, height = 18, fit = "contain" }),
      content,
    })
  end
  return content
end

local function renderItem(item, depth)
  if item.visible == false then
    return nil
  end
  if item.kind == "separator" then
    return ui.separator({ orientation = "horizontal", color = "outline_variant" })
  end

  local prefix = string.rep("  ", math.min(depth, 4))
  local accelerator = item.accelerator and ("  " .. item.accelerator) or ""
  local label = prefix .. toggleMark(item) .. (item.label or "") .. accelerator
  if item.kind == "submenu" then
    local rows = {
      withNativeIcon(item, ui.button({
        text = label .. (pendingSubmenus[item.id] and "  …" or "  ›"),
        variant = "ghost",
        enabled = item.enabled ~= false and item.visible ~= false and not pendingSubmenus[item.id],
        onClick = function()
          if expanded[item.id] then
            closeSubmenu(item)
          else
            openSubmenu(item)
          end
        end,
      })),
    }
    if expanded[item.id] then
      for _, child in ipairs(item.children or {}) do
        if child.visible ~= false then
          table.insert(rows, renderItem(child, depth + 1))
        end
      end
    end
    return ui.column({ gap = 2 }, rows)
  end

  if item.kind == "action" and item.action ~= nil then
    return withNativeIcon(item, ui.button({
      text = label,
      variant = "ghost",
      enabled = item.enabled ~= false and item.visible ~= false,
      onClick = function()
        activate(item)
      end,
    }))
  end

  if item.kind == "section" then
    return ui.column({ gap = 4 }, {
      ui.label({ text = item.label or "", color = "on_surface_variant", fontWeight = "medium" }),
      ui.column({ gap = 2 }, (function()
        local children = {}
        for _, child in ipairs(item.children or {}) do
          if child.visible ~= false then
            table.insert(children, renderItem(child, depth + 1))
          end
        end
        return children
      end)()),
    })
  end

  return ui.label({ text = label, color = "on_surface_variant" })
end

render = function()
  local menuResponse = snapshot and snapshot.menu
  local menu = responseSnapshot(menuResponse)
  local windowResponse = snapshot and snapshot.window
  local focusedWindow = focusedWindowFromResponse(windowResponse)
  local noFocusedWindow = hasNoFocusedWindow(windowResponse)
  local daemonError = errorMessage
    or responseError(windowResponse)
    or responseError(menuResponse)
  local heading = "No focused application"
  if focusedWindow then
    local app = focusedWindow.application or {}
    heading = app.name or app.app_id or app.value or focusedWindow.title or "Active application"
  end

  local body = {}
  if daemonError and daemonError ~= "" then
    table.insert(body, ui.label({ text = daemonError, color = "error" }))
  elseif noFocusedWindow then
    table.insert(body, ui.label({
      text = "Waiting for a focused application.",
      color = "on_surface_variant",
    }))
  elseif menu == nil then
    table.insert(body, ui.label({
      text = "No native menu is available for this window. The application may not export GTK or DBusMenu endpoints yet.",
      color = "on_surface_variant",
    }))
  else
    for _, item in ipairs(menu.items or {}) do
      if item.visible ~= false then
        table.insert(body, renderItem(item, 0))
      end
    end
    if #body == 0 then
      table.insert(body, ui.label({ text = "The native menu is empty.", color = "on_surface_variant" }))
    end
  end

  local sourceLabel = menu and menu.source and menu.source.provider or "No menu"
  if menu and menu.source and menu.source.provenance then
    sourceLabel ..= " · " .. menu.source.provenance
  end
  if menu and menu.source and menu.source.completeness == "partial" then
    sourceLabel ..= " · Partial"
  end
  if menu and menu.source and menu.source.note then
    sourceLabel ..= " — " .. menu.source.note
  end

  panel.render(ui.column({ flexGrow = 1, gap = 12, align = "stretch" }, {
    ui.row({ align = "center", justify = "space_between" }, {
      ui.label({ text = heading, fontSize = 16, fontWeight = "bold", flexGrow = 1 }),
      ui.button({ glyph = "refresh-cw", variant = "ghost", onClick = refresh }),
      ui.button({ glyph = "x", variant = "ghost", onClick = function() panel.close() end }),
    }),
    ui.label({
      text = focusedWindow and (focusedWindow.title or (focusedWindow.window and focusedWindow.window.value) or "") or "Waiting for a focused window",
      color = "on_surface_variant",
    }),
    ui.separator({ orientation = "horizontal" }),
    ui.scroll({ flexGrow = 1, gap = 3, align = "stretch" }, body),
    ui.row({ justify = "space_between", align = "center" }, {
      ui.label({ text = sourceLabel, color = "on_surface_variant" }),
      ui.button({ text = "Refresh", variant = "secondary", onClick = refresh }),
    }),
  }))
end

noctalia.state.watch("globalmenu.snapshot", function(value)
  if snapshot ~= nil and value ~= nil and snapshot.window_id ~= value.window_id then
    expanded = {}
  end
  snapshotGeneration += 1
  pendingSubmenus = {}
  snapshot = value
  render()
end)

noctalia.state.watch("globalmenu.error", function(value)
  errorMessage = value
  render()
end)

function onOpen(_context)
  noctalia.state.set("globalmenu.panelOpen", true)
  snapshot = noctalia.state.get("globalmenu.snapshot")
  errorMessage = noctalia.state.get("globalmenu.error")
  render()
  refresh()
end

function onClose()
  noctalia.state.set("globalmenu.panelOpen", false)
  expanded = {}
  pendingSubmenus = {}
end
