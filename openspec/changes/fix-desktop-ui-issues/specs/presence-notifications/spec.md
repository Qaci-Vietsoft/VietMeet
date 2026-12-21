## ADDED Requirements

### Requirement: Profile menu behaviour [Wave: MVP]
The profile menu SHALL open below the top bar, SHALL scroll inside the window when it is taller than the space, SHALL keep "Đăng xuất" in view, and SHALL close on Escape or a click outside it.

#### Scenario: Short window
- **WHEN** the user opens the menu in a 720 px high window
- **THEN** the menu ends inside the window, the theme button stays visible and "Đăng xuất" is visible

#### Scenario: Dismiss
- **GIVEN** the menu is open
- **WHEN** the user presses Escape, or clicks outside the menu
- **THEN** the menu closes
