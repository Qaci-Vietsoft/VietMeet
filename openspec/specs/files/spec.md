# files Specification

## Purpose

File attachments via presigned object storage, upload progress, Files tab, file preview, comments, and channel file versions.

## Requirements

### Requirement: Send a file [Wave: MVP]
A member SHALL be able to attach a file to a chat message or channel post, and members SHALL be able to download it.

#### Scenario: Send a PDF in chat
- **WHEN** Hà sends "bao-cao.pdf" in a group chat
- **THEN** members see a file card with name and size and can download the same bytes

#### Scenario: File over the limit
- **GIVEN** the organisation file size limit is 100 MB
- **WHEN** a member attaches a 150 MB file
- **THEN** the upload does not start and the limit is shown

#### Scenario: Quota reached
- **WHEN** an upload would exceed the organisation storage quota
- **THEN** the upload is refused with a quota message

#### Scenario: Upload interrupted
- **WHEN** the network drops during upload
- **THEN** no file card is posted and the member can retry

#### Scenario: Not a member
- **WHEN** a user who is not a member of the conversation requests a file from it
- **THEN** the request is refused

### Requirement: Files tab [Wave: MVP]
A chat and a channel SHALL each have a Files tab listing files shared in it, newest first, with name, sender, time and size.

#### Scenario: Channel Files tab
- **GIVEN** three files were posted in a channel
- **WHEN** a member opens the Files tab
- **THEN** the three files are listed newest first

#### Scenario: Message with the file deleted
- **WHEN** the author deletes the message that carried a file
- **THEN** the file is removed from the Files tab

### Requirement: Comments on a file [Wave: MVP]
A member SHALL be able to add comments on a shared file in a thread attached to that file.

#### Scenario: Comment on a file
- **WHEN** Linh comments "Trang 3 sai số" on Hà's file
- **THEN** the comment appears in the file's thread and Hà gets an Activity item

#### Scenario: File removed
- **GIVEN** the message carrying the file was deleted
- **WHEN** a member tries to comment on the file
- **THEN** the comment is refused because the file is no longer available

### Requirement: File preview [Wave: MVP]
The desktop SHALL preview PNG, JPEG, PDF and Markdown files inside VietMeet.

#### Scenario: Preview a PDF
- **WHEN** a member opens a three-page PDF
- **THEN** its pages are shown in VietMeet

#### Scenario: Unsupported or damaged file
- **WHEN** a member opens a .docx or a damaged PDF
- **THEN** VietMeet offers download instead of a preview

### Requirement: Channel file versions [Wave: MVP]
Uploading a file with the same name to the same channel SHALL add a new version of that file, and members SHALL be able to open earlier versions.

#### Scenario: Second upload with the same name
- **GIVEN** "ke-hoach.xlsx" exists in a channel
- **WHEN** a member uploads another "ke-hoach.xlsx"
- **THEN** the Files tab shows one entry at version 2 and version 1 is still downloadable

#### Scenario: Same name in another channel
- **WHEN** a file with the same name is uploaded to a different channel
- **THEN** it is a separate file at version 1
