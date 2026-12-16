## ADDED Requirements

### Requirement: Virtual background and background blur [Wave: Beta]

The desktop client SHALL provide local on-device background blur and custom static image virtual backgrounds processed before video encoding, with no video frames sent to external cloud services for segmentation.

#### Scenario: Enabling background blur on pre-join screen

- **WHEN** a user toggles "Làm mờ nền" in the pre-join preview
- **THEN** the local segmentation filter blurs the background in the preview and in the outgoing camera stream while keeping CPU/GPU overhead bounded.
