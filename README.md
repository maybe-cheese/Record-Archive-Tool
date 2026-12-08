# Record-Archive-Tool
호환되는 XLSX 파일을 HTML로 변환해 데이터를 쉽게 보기 위한 보조 도구입니다.  
Rust 기반의 Windows용 포터블 프로그램이며, 생성된 HTML은 모바일 환경에서도 단독으로 열람할 수 있습니다.  

> [!NOTE]
> 모든 XLSX 파일을 지원하는 것은 아니며, 프로그램에서 요구하는 데이터 구조를 갖춘 XLSX 파일만 변환할 수 있습니다.  
> XLSX 필요 헤더: `Stream_Cv`, `Stream_Date`, `Stream_title`, `Stream_Planform`, `Stream_MEGALinks`, `Stream_MovieSize`, `Stream_m4aSize`, `Stream_telegram_Link`  
첫 번째 시트의 첫 번째 행에 필수 헤더가 있어야 하며, 링크 데이터도 지정된 형식을 충족해야 합니다.

## 다운로드
[GitHub Releases](https://github.com/maybe-cheese/Record-Archive-Tool/releases)에서 최신 버전을 다운로드할 수 있습니다.  

---

## 주요 기능
- 호환되는 XLSX 파일 검증 후 HTML로 변환.
- 변환된 HTML의 로컬 서버 실행(외부 접속 불가).
- 검색·필터·즐겨찾기·링크 열람 기록 관리.
- 데이터에 포함된 링크를 버튼으로 제공.


## 사용 방법
1. record-archive-tool.exe 실행.
2. 호환되는 XLSX 파일을 끌어다 놓거나 아카이브 탭에서 XLSX 경로를 지정합니다. 기존 HTML만 지정하여 열람할 수도 있습니다.
3. 아카이브 열기를 누르면 로컬 서버가 실행되며, 브라우저에서 데이터를 확인할 수 있습니다.
4. 원본 XLSX가 갱신/변경됐을 경우, 필요에 따라 'HTML 다시 생성'을 사용하여 HTML을 갱신할 수 있습니다(자동으로 갱신되지 않습니다).  

### 즐겨찾기
로컬 서버를 통해 실행된 브라우저에서 좌측의 별표를 클릭하여 즐겨찾기 추가·삭제가 가능하며, 프로그램의 즐겨찾기 탭에서 별도로 관리할 수 있습니다.  
즐겨찾기 변경 사항은 SQLite 데이터베이스에 즉시 저장됩니다.  
프로그램 실행 시 DB의 최신 즐겨찾기 정보가 HTML에 자동으로 반영되며, 웹페이지의 저장 버튼을 통해 수동으로 반영할 수도 있습니다.  
HTML 단독 실행 시에는 저장된 즐겨찾기의 열람만 가능하며, 추가 및 삭제는 불가능합니다.

### 열람 기록
로컬 서버를 통해 실행된 HTML에서 링크를 열면 열람 기록이 저장됩니다.  
저장된 기록은 프로그램의 열람 기록 탭에서 확인하고 삭제할 수 있습니다.  
실제 영상의 재생 여부나 시청 완료 여부는 확인하지 않습니다.  
> [!WARNING]
>  생성된 HTML에는 원본 데이터, 링크 및 즐겨찾기 정보가 포함되므로 외부 공유는 권장하지 않습니다.
---
### 로컬 서버 연동 유무에 따른 지원 기능
| 기능 | 로컬 서버 연동 | HTML 단독 |
| :---: | :---: | :---: |
| 기본 기능 | O | O |
| 검색 및 필터링 | O | O |
| 즐겨찾기 조회 | O | O |
| 즐겨찾기 추가·삭제 | O | X |
| 열람 기록 저장 | O | X |
| 열람 기록 관리 | O | X |
---
### 작동 방식
Rust가 XLSX의 데이터를 읽고 JSON 변환하여 gzip 압축 후 HTML에 내장합니다.  
프로그램을 통해 실행 시 로컬 서버와 SQLite를 이용해 개인 기록을 관리합니다.  
생성된 HTML은 최신 브라우저에서 단독으로 열 수 있습니다.
> [!NOTE]
> Windows 환경에서 프로그램 실행 및 Chrome을 통한 HTML 열람을 확인했습니다.  
> Android 환경에서는 Chrome을 통한 HTML 단독 실행을 확인했습니다.  
> 다른 환경(Linux, macOS, iOS 등)에서는 확인하지 않았습니다.

### 개인 데이터
즐겨찾기, 열람 기록 및 프로그램 설정은 다음 경로에 별도로 저장됩니다.

`%LOCALAPPDATA%\Record archive tool`

기본 저장 위치이며 설정 탭에서 다른 폴더로 변경할 수 있습니다. EXE 옆 `config.json`에는 DB 폴더·XLSX·HTML 경로만 저장됩니다.  
프로그램 폴더 내부 경로는 상대 경로로 저장되므로, EXE와 JSON 및 파일을 함께 옮길 수 있습니다.

데이터 저장 위치를 변경하면 기존 DB와 작업 로그를 복제한 뒤 새 위치를 사용합니다. 대상에 DB가 있으면 확인 후 해당 DB로 전환하며 자동 병합하거나 덮어쓰지 않습니다. 동일한 로그는 중복 복제하지 않고 이름이 같은 다른 로그는 별도 이름으로 보존합니다. 원본 DB와 로그는 기존 위치에 남습니다. 다른 PC로 옮길 때에는 프로그램을 종료한 뒤 EXE, JSON, DB 및 필요한 XLSX/HTML을 함께 복사하세요. 외부 절대 경로는 새 PC에서 다시 지정해야 합니다. DB가 없거나 JSON이 잘못된 경우 기존 데이터를 자동 초기화하지 않습니다. 경로 변경 전에 다른 RAT 인스턴스를 종료하세요.

### 업데이트 확인
프로그램 시작 시 GitHub의 최신 정식 릴리스를 확인하며, 새 버전이 있으면 GUI 하단에 링크를 표시합니다. 설정에서 확인을 끌 수 있습니다. 자동 다운로드나 설치는 하지 않으며, 인터넷 연결 없이도 기존 기능을 사용할 수 있습니다.

## 지원 환경 및 주의사항
Windows 10/11 x64 및 최신 브라우저를 대상으로 합니다.  
일반 사용에 Rust, Python, Node.js, Excel 또는 별도 SQLite 설치는 필요하지 않습니다.  
서명되지 않은 실행 파일은 Windows 보안 경고가 표시될 수 있습니다.

## 개발
본 프로젝트는 Google Gemini 및 OpenAI ChatGPT를 활용하여 개발되었습니다.
프로그램의 기능 설계, 테스트, 검증 및 유지관리는 개발자가 수행합니다.

### 라이선스
[MIT License](LICENSE) · Copyright (c) 2026 MaybeCheese.

프로젝트 자체 소스코드는 MIT 라이선스를 따릅니다.  
외부 라이브러리, 내장 글꼴 및 Windows 실행 파일에 포함된 Microsoft C/C++ 런타임에는 각각의 라이선스가 적용됩니다.

- [제3자 라이선스 고지](https://github.com/maybe-cheese/Record-Archive-Tool/blob/main/THIRD_PARTY_NOTICES.md)
- [외부 구성 요소 라이선스](THIRD_PARTY_LICENSES.txt)

문의 및 오류 보고: [GitHub Issues](https://github.com/maybe-cheese/Record-Archive-Tool/issues)
