local fakeHsPath, renderedConfigPath = ...

hs = dofile(fakeHsPath)
dofile(renderedConfigPath)

local menubar = assert(hs._menubars[1], "escaped timezone menubar was not created")
local task = assert(hs._tasks[1], "escaped timezone task was not created")
task:complete(0, "12:00\n")
local image = assert(menubar.icon, "escaped timezone image was not rendered")
assert(#image.elements == 2)
assert(image.elements[1].text:getString() == 'Quote " and slash \\\\')
assert(image.elements[2].text:getString() == "12:00")
