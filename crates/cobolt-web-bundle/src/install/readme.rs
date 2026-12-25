//! `README.txt` of an install package for every system (spec 118 R11): what the server needs, which folder is for which
//! system, how to install on each, how to update, how to install without questions, the systems that are not in the package
//! and why, and what to do when something fails. Plain text, in the package's language, with CRLF line ends so that every
//! Notepad shows it as lines.

use super::{with_slots, Lang, Serves, TargetOs};

/// One folder of the package: a complete package of one system.
#[derive(Debug, Clone)]
pub struct ReadmeFolder {
    /// The folder's name: the system (`linux-x86_64`), or the operating system (`linux`) for a package with no Backend.
    pub folder: String,
    pub os: TargetOs,
    /// The processor (`x86_64`, `aarch64`); `None` for a package with no Backend, which runs on any.
    pub arch: Option<String>,
    /// The install script's file name.
    pub script: String,
    /// The file a person double-clicks, when the system has one.
    pub launcher: Option<String>,
}

/// A system that is not in the package, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// Only a machine of `os` makes it (macOS: the code signature; Windows: no runner of it is published yet).
    OnlyOn { system: String, os: TargetOs },
    /// It was tried and not made: the reason, as the tools word it.
    Failed { system: String, why: String },
}

/// The facts the README is written from.
#[derive(Debug, Clone)]
pub struct Readme<'a> {
    pub project: &'a str,
    /// The version of PowerRustCOBOL AI that made the package.
    pub version: &'a str,
    pub lang: Lang,
    pub folders: Vec<ReadmeFolder>,
    pub missing: Vec<Missing>,
    /// The site uses https: the installer asks for a certificate and its key.
    pub wss: bool,
    /// The secrets the Backend reads; the installer asks for each.
    pub secrets: &'a [String],
    /// The Backend's `[auth] own_sessions = true`: the application signs its users in itself and the Backend accepts
    /// no outside sign-in (spec 121). The README says so, so whoever installs it knows where the protection is.
    pub own_sessions: bool,
    /// Who calls the Backend. A package for an application has no site: it says how the application reaches the server.
    pub serves: Serves,
}

type Row = (&'static str, [&'static str; 6]);

/// The README's sentences: English, Spanish, Portuguese (Brazil), Japanese, Chinese (Simplified), French. A `{}` is where a
/// value goes, in order; every language of a row has the same number of them.
const TEXT: &[Row] = &[
    ("title", ["{} — installation package", "{} — paquete de instalación", "{} — pacote de instalação", "{} — インストールパッケージ", "{} — 安装包", "{} — paquet d'installation"]),
    (
        "made",
        [
            "Made by PowerRustCOBOL AI {}. Read this before you install.",
            "Creado por PowerRustCOBOL AI {}. Léalo antes de instalar.",
            "Criado pelo PowerRustCOBOL AI {}. Leia antes de instalar.",
            "PowerRustCOBOL AI {} で作成。インストールの前にお読みください。",
            "由 PowerRustCOBOL AI {} 生成。安装前请先阅读。",
            "Créé par PowerRustCOBOL AI {}. À lire avant d'installer.",
        ],
    ),
    (
        "what_app",
        [
            "This package installs the Backend of {} on a server: the programs and the data the application calls. The application itself is installed on people's own computers or devices, not by this package.",
            "Este paquete instala en un servidor el Backend de {}: los programas y los datos a los que llama la aplicación. La aplicación en sí se instala en los equipos o dispositivos de las personas, no con este paquete.",
            "Este pacote instala num servidor o Backend de {}: os programas e os dados que a aplicação chama. A aplicação em si é instalada nos computadores ou aparelhos das pessoas, não por este pacote.",
            "このパッケージは {} の Backend（アプリケーションが呼び出すプログラムとデータ）をサーバーにインストールします。アプリケーション本体は各利用者のコンピューターまたはデバイスにインストールするもので、このパッケージには含まれません。",
            "此安装包在服务器上安装 {} 的后端：应用所调用的程序和数据。应用本身安装在用户自己的计算机或设备上，不由此安装包安装。",
            "Ce paquet installe sur un serveur le Backend de {} : les programmes et les données que l'application appelle. L'application elle-même s'installe sur les ordinateurs ou appareils des utilisateurs, pas avec ce paquet.",
        ],
    ),
    ("h_need", ["WHAT YOU NEED", "LO QUE NECESITA", "O QUE VOCÊ PRECISA", "必要なもの", "准备事项", "CE QU'IL VOUS FAUT"]),
    (
        "need_admin",
        [
            "An administrator account on the server: the installer asks for its password (on Windows, for permission).",
            "Una cuenta de administrador en el servidor: el instalador pide su contraseña (en Windows, permiso).",
            "Uma conta de administrador no servidor: o instalador pede a senha dela (no Windows, permissão).",
            "サーバーの管理者アカウント。インストーラーがパスワード（Windows では許可）を求めます。",
            "服务器上的管理员账户：安装程序会要求输入其密码（在 Windows 上则要求授权）。",
            "Un compte administrateur sur le serveur : l'installateur demande son mot de passe (sous Windows, une autorisation).",
        ],
    ),
    (
        "need_nginx",
        [
            "nginx installed on the server. The installer adds this application to it; it does not install nginx itself.",
            "nginx instalado en el servidor. El instalador le añade esta aplicación; no instala nginx.",
            "nginx instalado no servidor. O instalador adiciona esta aplicação a ele; não instala o nginx.",
            "サーバーにインストール済みの nginx。インストーラーはこのアプリケーションを nginx に追加しますが、nginx 自体はインストールしません。",
            "服务器上已安装 nginx。安装程序会把此应用添加到 nginx 中，但不会安装 nginx 本身。",
            "nginx installé sur le serveur. L'installateur y ajoute cette application ; il n'installe pas nginx lui-même.",
        ],
    ),
    (
        "need_name",
        [
            "The server's name or IP address, as people will type it to open the site. The installer asks for it and suggests the server's own name.",
            "El nombre o la dirección IP del servidor, tal como se escribirá para abrir el sitio. El instalador lo pregunta y propone el nombre del propio servidor.",
            "O nome ou o endereço IP do servidor, como as pessoas vão digitá-lo para abrir o site. O instalador pergunta e sugere o nome do próprio servidor.",
            "サイトを開くときに入力するサーバー名または IP アドレス。インストーラーが尋ね、サーバー自身の名前を提案します。",
            "服务器名称或 IP 地址，即用户打开站点时输入的内容。安装程序会询问，并建议使用服务器自身的名称。",
            "Le nom ou l'adresse IP du serveur, tel qu'on le tapera pour ouvrir le site. L'installateur le demande et propose le nom du serveur lui-même.",
        ],
    ),
    (
        "need_cert",
        [
            "A certificate for that name or IP address and its private key, as two PEM files: the page reaches its Backend only over an encrypted connection (https).",
            "Un certificado para ese nombre o dirección IP y su clave privada, en dos archivos PEM: la página solo llega a su Backend por una conexión cifrada (https).",
            "Um certificado para esse nome ou endereço IP e a chave privada dele, em dois arquivos PEM: a página só chega ao Backend por uma conexão criptografada (https).",
            "その名前または IP アドレスの証明書と秘密鍵（2 つの PEM ファイル）。ページは暗号化された接続（https）でのみ Backend に接続します。",
            "该名称或 IP 地址的证书及其私钥（两个 PEM 文件）：页面只通过加密连接（https）访问后端。",
            "Un certificat pour ce nom ou cette adresse IP et sa clé privée, en deux fichiers PEM : la page ne joint son Backend que par une connexion chiffrée (https).",
        ],
    ),
    (
        "need_name_app",
        [
            "The server's name or IP address, as the application will call it. The installer asks for it.",
            "El nombre o la dirección IP del servidor, tal como lo llamará la aplicación. El instalador lo pregunta.",
            "O nome ou o endereço IP do servidor, como a aplicação vai chamá-lo. O instalador pergunta.",
            "アプリケーションが接続するサーバー名または IP アドレス。インストーラーが尋ねます。",
            "应用连接服务器时使用的名称或 IP 地址。安装程序会询问。",
            "Le nom ou l'adresse IP du serveur, tel que l'application l'appellera. L'installateur le demande.",
        ],
    ),
    (
        "need_cert_app",
        [
            "A certificate for that name or IP address and its private key, as two PEM files: the application reaches the Backend only over an encrypted connection (wss).",
            "Un certificado para ese nombre o dirección IP y su clave privada, en dos archivos PEM: la aplicación solo llega al Backend por una conexión cifrada (wss).",
            "Um certificado para esse nome ou endereço IP e a chave privada dele, em dois arquivos PEM: a aplicação só chega ao Backend por uma conexão criptografada (wss).",
            "その名前または IP アドレスの証明書と秘密鍵（2 つの PEM ファイル）。アプリケーションは暗号化された接続（wss）でのみ Backend に接続します。",
            "该名称或 IP 地址的证书及其私钥（两个 PEM 文件）：应用只通过加密连接（wss）访问后端。",
            "Un certificat pour ce nom ou cette adresse IP et sa clé privée, en deux fichiers PEM : l'application ne joint le Backend que par une connexion chiffrée (wss).",
        ],
    ),
    (
        "need_secrets",
        [
            "The values of these secrets, which the installer asks for: {}.",
            "Los valores de estos secretos, que el instalador le pedirá: {}.",
            "Os valores destes segredos, que o instalador vai pedir: {}.",
            "インストーラーが入力を求める次のシークレットの値: {}。",
            "安装程序会要求输入以下密钥的值：{}。",
            "Les valeurs de ces secrets, que l'installateur demande : {}.",
        ],
    ),
    ("h_folders", ["WHICH FOLDER", "QUÉ CARPETA", "QUAL PASTA", "どのフォルダか", "使用哪个文件夹", "QUEL DOSSIER"]),
    (
        "folders_intro",
        [
            "Each folder installs the application on one kind of server. Copy the folder that matches your server, with all its files:",
            "Cada carpeta instala la aplicación en un tipo de servidor. Copie la carpeta que corresponde a su servidor, con todos sus archivos:",
            "Cada pasta instala a aplicação em um tipo de servidor. Copie a pasta que corresponde ao seu servidor, com todos os arquivos:",
            "各フォルダは 1 種類のサーバー用のインストール一式です。サーバーに合ったフォルダを、中のファイルごとコピーしてください:",
            "每个文件夹用于在一种服务器上安装此应用。请把与服务器相符的文件夹连同其中所有文件一起复制过去：",
            "Chaque dossier installe l'application sur un type de serveur. Copiez le dossier qui correspond à votre serveur, avec tous ses fichiers :",
        ],
    ),
    ("arch_x86_64", ["Intel or AMD, 64-bit", "Intel o AMD, 64 bits", "Intel ou AMD, 64 bits", "Intel または AMD、64 ビット", "Intel 或 AMD，64 位", "Intel ou AMD, 64 bits"]),
    (
        "arch_aarch64",
        ["ARM, 64-bit (Apple silicon on a Mac)", "ARM, 64 bits (Apple silicon en un Mac)", "ARM, 64 bits (Apple silicon num Mac)", "ARM、64 ビット（Mac では Apple シリコン）", "ARM，64 位（Mac 上为 Apple 芯片）", "ARM, 64 bits (Apple silicon sur un Mac)"],
    ),
    ("arch_any", ["any processor", "cualquier procesador", "qualquer processador", "プロセッサーの種類は問いません", "任意处理器", "tout processeur"]),
    ("h_install", ["HOW TO INSTALL", "CÓMO INSTALAR", "COMO INSTALAR", "インストール方法", "安装方法", "COMMENT INSTALLER"]),
    (
        "inst_macos",
        [
            "On a Mac: in the {} folder, double-click {}. If macOS says it cannot be opened, right-click it, choose Open, and confirm. A Terminal window opens, asks a few questions, then asks for your password.",
            "En un Mac: en la carpeta {}, haga doble clic en {}. Si macOS dice que no se puede abrir, haga clic derecho sobre él, elija Abrir y confirme. Se abre una ventana de Terminal que hace unas preguntas y luego pide su contraseña.",
            "Num Mac: na pasta {}, dê um duplo clique em {}. Se o macOS disser que ele não pode ser aberto, clique nele com o botão direito, escolha Abrir e confirme. Uma janela do Terminal se abre, faz algumas perguntas e depois pede sua senha.",
            "Mac の場合: {} フォルダ内の {} をダブルクリックします。macOS が「開けません」と表示したら、右クリックして「開く」を選び、確認してください。ターミナルのウィンドウが開いていくつか質問し、その後パスワードを求めます。",
            "在 Mac 上：在 {} 文件夹中双击 {}。如果 macOS 提示无法打开，请右键点按它，选择“打开”并确认。终端窗口会打开，提出几个问题，然后要求输入密码。",
            "Sur un Mac : dans le dossier {}, double-cliquez sur {}. Si macOS dit qu'il ne peut pas être ouvert, faites un clic droit dessus, choisissez Ouvrir et confirmez. Une fenêtre Terminal s'ouvre, pose quelques questions, puis demande votre mot de passe.",
        ],
    ),
    (
        "inst_linux",
        [
            "On Linux: open a terminal in the {} folder and type:",
            "En Linux: abra una terminal en la carpeta {} y escriba:",
            "No Linux: abra um terminal na pasta {} e digite:",
            "Linux の場合: {} フォルダでターミナルを開き、次のように入力します:",
            "在 Linux 上：在 {} 文件夹中打开终端，输入：",
            "Sous Linux : ouvrez un terminal dans le dossier {} et tapez :",
        ],
    ),
    (
        "inst_linux2",
        [
            "It asks a few questions, then asks for your password (sudo).",
            "Hace unas preguntas y luego pide su contraseña (sudo).",
            "Ele faz algumas perguntas e depois pede sua senha (sudo).",
            "いくつか質問した後、パスワード（sudo）を求めます。",
            "它会提出几个问题，然后要求输入密码（sudo）。",
            "Il pose quelques questions, puis demande votre mot de passe (sudo).",
        ],
    ),
    (
        "inst_windows",
        [
            "On Windows: in the {} folder, double-click {}. A window asks a few questions; then Windows asks to allow changes: answer Yes, and the installation goes on in a new window. If Windows says it protected your PC, choose More info, then Run anyway.",
            "En Windows: en la carpeta {}, haga doble clic en {}. Una ventana hace unas preguntas; luego Windows pide permitir cambios: responda Sí y la instalación sigue en una ventana nueva. Si Windows dice que protegió su PC, elija Más información y luego Ejecutar de todas formas.",
            "No Windows: na pasta {}, dê um duplo clique em {}. Uma janela faz algumas perguntas; depois o Windows pede para permitir alterações: responda Sim e a instalação continua numa nova janela. Se o Windows disser que protegeu o computador, escolha Mais informações e depois Executar assim mesmo.",
            "Windows の場合: {} フォルダ内の {} をダブルクリックします。ウィンドウでいくつか質問した後、Windows が変更の許可を求めるので「はい」を選ぶと、新しいウィンドウでインストールが続きます。「Windows によって PC が保護されました」と表示されたら、「詳細情報」を選び、「実行」を選んでください。",
            "在 Windows 上：在 {} 文件夹中双击 {}。一个窗口会提出几个问题；随后 Windows 会请求允许更改：选择“是”，安装将在新窗口中继续。如果 Windows 提示“已保护你的电脑”，请选择“更多信息”，然后选择“仍要运行”。",
            "Sous Windows : dans le dossier {}, double-cliquez sur {}. Une fenêtre pose quelques questions ; puis Windows demande d'autoriser les modifications : répondez Oui, et l'installation continue dans une nouvelle fenêtre. Si Windows dit avoir protégé votre PC, choisissez Informations complémentaires, puis Exécuter quand même.",
        ],
    ),
    (
        "inst_answers",
        [
            "Each question proposes a value in brackets: press Enter to keep it. At the end, the installer prints the address of the site.",
            "Cada pregunta propone un valor entre corchetes: pulse Intro para mantenerlo. Al final, el instalador muestra la dirección del sitio.",
            "Cada pergunta propõe um valor entre colchetes: tecle Enter para mantê-lo. No final, o instalador mostra o endereço do site.",
            "各質問では角かっこ内に値が提案されます。そのままでよければ Enter を押してください。最後にサイトのアドレスが表示されます。",
            "每个问题都会在方括号中给出建议值：按 Enter 即可保留。最后，安装程序会显示站点地址。",
            "Chaque question propose une valeur entre crochets : appuyez sur Entrée pour la garder. À la fin, l'installateur affiche l'adresse du site.",
        ],
    ),
    (
        "inst_answers_app",
        [
            "Each question proposes a value in brackets: press Enter to keep it. At the end, the installer prints the address the application calls.",
            "Cada pregunta propone un valor entre corchetes: pulse Intro para mantenerlo. Al final, el instalador muestra la dirección a la que llama la aplicación.",
            "Cada pergunta propõe um valor entre colchetes: tecle Enter para mantê-lo. No final, o instalador mostra o endereço que a aplicação chama.",
            "各質問では角かっこ内に値が提案されます。そのままでよければ Enter を押してください。最後にアプリケーションが接続するアドレスが表示されます。",
            "每个问题都会在方括号中给出建议值：按 Enter 即可保留。最后，安装程序会显示应用所连接的地址。",
            "Chaque question propose une valeur entre crochets : appuyez sur Entrée pour la garder. À la fin, l'installateur affiche l'adresse que l'application appelle.",
        ],
    ),
    ("h_connect", ["CONNECT THE APPLICATION", "CONECTAR LA APLICACIÓN", "CONECTAR A APLICAÇÃO", "アプリケーションの接続", "连接应用", "CONNECTER L'APPLICATION"]),
    (
        "connect_desktop",
        [
            "On each computer that runs the application, set this environment variable to the address the installer printed, then start the application:",
            "En cada equipo que ejecuta la aplicación, asigne a esta variable de entorno la dirección que mostró el instalador y luego inicie la aplicación:",
            "Em cada computador que roda a aplicação, defina esta variável de ambiente com o endereço que o instalador mostrou e depois abra a aplicação:",
            "アプリケーションを実行する各コンピューターで、次の環境変数にインストーラーが表示したアドレスを設定してから、アプリケーションを起動してください:",
            "在运行该应用的每台计算机上，将以下环境变量设为安装程序显示的地址，然后启动应用：",
            "Sur chaque ordinateur qui exécute l'application, donnez à cette variable d'environnement l'adresse affichée par l'installateur, puis lancez l'application :",
        ],
    ),
    (
        "connect_token",
        [
            "If the application does not sign its users in itself, set the user's access token too, or where to read it (env:NAME or file:PATH):",
            "Si la aplicación no identifica ella misma a sus usuarios, defina también el token de acceso del usuario, o de dónde leerlo (env:NAME o file:PATH):",
            "Se a aplicação não faz ela mesma o login dos usuários, defina também o token de acesso do usuário, ou de onde lê-lo (env:NAME ou file:PATH):",
            "アプリケーションが自分でユーザーをサインインさせない場合は、ユーザーのアクセストークン、またはその読み取り元（env:NAME または file:PATH）も設定してください:",
            "如果应用不自行完成用户登录，还需设置用户的访问令牌，或读取它的位置（env:NAME 或 file:PATH）：",
            "Si l'application ne connecte pas elle-même ses utilisateurs, définissez aussi le jeton d'accès de l'utilisateur, ou l'endroit où le lire (env:NAME ou file:PATH) :",
        ],
    ),
    (
        "connect_mobile",
        [
            "The application carries the address of its Backend. When the address the installer printed is another one, the developer sets it as the Backend address in Mobile Settings and builds the application again.",
            "La aplicación lleva dentro la dirección de su Backend. Si la dirección que mostró el instalador es otra, el desarrollador la define como dirección del Backend en la configuración móvil y vuelve a compilar la aplicación.",
            "A aplicação leva dentro dela o endereço do Backend. Se o endereço que o instalador mostrou for outro, o desenvolvedor o define como endereço do Backend nas configurações móveis e compila a aplicação de novo.",
            "アプリケーションには Backend のアドレスが組み込まれています。インストーラーが表示したアドレスと異なる場合は、開発者がモバイル設定で Backend のアドレスを変更し、アプリケーションをビルドし直します。",
            "应用中包含其后端的地址。如果安装程序显示的地址不同，开发者需在移动设置中将其设为后端地址，并重新构建应用。",
            "L'application contient l'adresse de son Backend. Si l'adresse affichée par l'installateur est différente, le développeur l'indique comme adresse du Backend dans les paramètres mobiles et recompile l'application.",
        ],
    ),
    ("h_update", ["UPDATE OR REINSTALL", "ACTUALIZAR O REINSTALAR", "ATUALIZAR OU REINSTALAR", "更新・再インストール", "更新或重新安装", "METTRE À JOUR OU RÉINSTALLER"]),
    (
        "update",
        [
            "Run the installer of the new package the same way. It proposes the answers of the last installation and keeps the application's records (the data folder), its secrets and its logs.",
            "Ejecute el instalador del paquete nuevo de la misma forma. Propone las respuestas de la instalación anterior y conserva los registros de la aplicación (la carpeta data), sus secretos y sus registros de actividad.",
            "Execute o instalador do novo pacote da mesma forma. Ele propõe as respostas da instalação anterior e mantém os registros da aplicação (a pasta data), os segredos e os logs.",
            "新しいパッケージのインストーラーを同じ方法で実行します。前回の回答が提案され、アプリケーションのレコード（data フォルダ）、シークレット、ログは保持されます。",
            "以相同方式运行新安装包的安装程序。它会提议上次安装时的回答，并保留应用的记录（data 文件夹）、密钥和日志。",
            "Lancez l'installateur du nouveau paquet de la même façon. Il propose les réponses de la dernière installation et conserve les enregistrements de l'application (le dossier data), ses secrets et ses journaux.",
        ],
    ),
    ("h_auto", ["INSTALL WITHOUT QUESTIONS", "INSTALAR SIN PREGUNTAS", "INSTALAR SEM PERGUNTAS", "質問なしでインストール", "无提问安装", "INSTALLER SANS QUESTIONS"]),
    (
        "auto_intro",
        [
            "For administrators and scripts: give the values as parameters and the installer asks nothing.",
            "Para administradores y scripts: indique los valores como parámetros y el instalador no pregunta nada.",
            "Para administradores e scripts: informe os valores como parâmetros e o instalador não pergunta nada.",
            "管理者やスクリプト向け: 値をパラメーターで指定すると、インストーラーは何も質問しません。",
            "适用于管理员和脚本：以参数形式给出各项值，安装程序便不会提问。",
            "Pour les administrateurs et les scripts : donnez les valeurs en paramètres et l'installateur ne pose aucune question.",
        ],
    ),
    (
        "auto_admin_win",
        [
            "(in a PowerShell window opened as Administrator)",
            "(en una ventana de PowerShell abierta como administrador)",
            "(numa janela do PowerShell aberta como administrador)",
            "（管理者として開いた PowerShell ウィンドウで）",
            "（在以管理员身份打开的 PowerShell 窗口中）",
            "(dans une fenêtre PowerShell ouverte en tant qu'administrateur)",
        ],
    ),
    (
        "auto_env",
        [
            "The environment file has one NAME=value line for each secret: {}.",
            "El archivo de entorno tiene una línea NAME=value por cada secreto: {}.",
            "O arquivo de ambiente tem uma linha NAME=value para cada segredo: {}.",
            "環境ファイルには、シークレットごとに NAME=value の行を 1 行ずつ書きます: {}。",
            "环境文件中每个密钥占一行，格式为 NAME=value：{}。",
            "Le fichier d'environnement contient une ligne NAME=value par secret : {}.",
        ],
    ),
    (
        "auto_help",
        [
            "Add --help (on Windows, -Help) to see every parameter.",
            "Añada --help (en Windows, -Help) para ver todos los parámetros.",
            "Acrescente --help (no Windows, -Help) para ver todos os parâmetros.",
            "--help（Windows では -Help）を付けると、すべてのパラメーターが表示されます。",
            "加上 --help（Windows 上为 -Help）可查看所有参数。",
            "Ajoutez --help (sous Windows, -Help) pour voir tous les paramètres.",
        ],
    ),
    ("h_missing", ["NOT IN THIS PACKAGE", "NO INCLUIDO EN ESTE PAQUETE", "FORA DESTE PACOTE", "このパッケージに含まれないもの", "本安装包未包含", "ABSENT DE CE PAQUET"]),
    (
        "missing_mac",
        [
            "{}: a package for macOS is made on a Mac. Package the project on a Mac to add it.",
            "{}: el paquete para macOS se crea en un Mac. Empaquete el proyecto en un Mac para añadirlo.",
            "{}: o pacote para macOS é criado num Mac. Empacote o projeto num Mac para incluí-lo.",
            "{}: macOS 用のパッケージは Mac で作成します。追加するには Mac でプロジェクトをパッケージ化してください。",
            "{}：macOS 安装包须在 Mac 上生成。如需包含，请在 Mac 上打包该项目。",
            "{} : le paquet pour macOS se fait sur un Mac. Empaquetez le projet sur un Mac pour l'ajouter.",
        ],
    ),
    (
        "missing_windows",
        [
            "{}: a package for Windows is made on Windows. Package the project on a Windows computer to add it.",
            "{}: el paquete para Windows se crea en Windows. Empaquete el proyecto en un equipo con Windows para añadirlo.",
            "{}: o pacote para Windows é criado no Windows. Empacote o projeto num computador com Windows para incluí-lo.",
            "{}: Windows 用のパッケージは Windows で作成します。追加するには Windows のコンピューターでプロジェクトをパッケージ化してください。",
            "{}：Windows 安装包须在 Windows 上生成。如需包含，请在 Windows 计算机上打包该项目。",
            "{} : le paquet pour Windows se fait sous Windows. Empaquetez le projet sur un ordinateur Windows pour l'ajouter.",
        ],
    ),
    (
        "missing_linux",
        [
            "{}: a package for Linux is made on Linux, or on any computer whose PowerRustCOBOL AI lists the Linux runner. Package the project there to add it.",
            "{}: el paquete para Linux se crea en Linux, o en cualquier equipo cuyo PowerRustCOBOL AI incluya el runner de Linux. Empaquete el proyecto allí para añadirlo.",
            "{}: o pacote para Linux é criado no Linux, ou em qualquer computador cujo PowerRustCOBOL AI inclua o runner do Linux. Empacote o projeto lá para incluí-lo.",
            "{}: Linux 用のパッケージは Linux 上、または Linux 用ランナーを含む PowerRustCOBOL AI のあるコンピューターで作成します。追加するにはそこでプロジェクトをパッケージ化してください。",
            "{}：Linux 安装包须在 Linux 上生成，或在其 PowerRustCOBOL AI 带有 Linux 运行器的计算机上生成。如需包含，请在那里打包该项目。",
            "{} : le paquet pour Linux se fait sous Linux, ou sur tout ordinateur dont PowerRustCOBOL AI fournit le runner Linux. Empaquetez le projet là pour l'ajouter.",
        ],
    ),
    ("missing_failed", ["{}: not made. {}", "{}: no se creó. {}", "{}: não foi criado. {}", "{}: 作成できませんでした。{}", "{}：未能生成。{}", "{} : non créé. {}"]),
    ("h_signin", ["SIGNING IN", "INICIO DE SESIÓN", "LOGIN", "サインイン", "登录", "CONNEXION"]),
    (
        "own_sessions",
        [
            "This application signs its users in itself: its sign-in program checks the user and the password and opens a session, and every other program of its Backend answers only to a valid session. The Backend accepts no sign-in from an outside provider ([auth] own_sessions = true in backend.toml).",
            "Esta aplicación identifica a sus usuarios ella misma: su programa de inicio de sesión comprueba el usuario y la contraseña y abre una sesión, y los demás programas de su Backend solo responden a una sesión válida. El Backend no acepta inicios de sesión de un proveedor externo ([auth] own_sessions = true en backend.toml).",
            "Esta aplicação faz o login dos usuários ela mesma: o programa de login confere o usuário e a senha e abre uma sessão, e os demais programas do Backend só respondem a uma sessão válida. O Backend não aceita login de um provedor externo ([auth] own_sessions = true no backend.toml).",
            "このアプリケーションはユーザーのサインインを自分で行います。サインイン用のプログラムがユーザーとパスワードを確認してセッションを開き、Backend のほかのプログラムは有効なセッションにだけ応答します。Backend は外部プロバイダーのサインインを受け付けません（backend.toml の [auth] own_sessions = true）。",
            "此应用自行完成用户登录：其登录程序核对用户名和密码并打开会话，后端的其他程序只响应有效的会话。后端不接受外部提供方的登录（backend.toml 中的 [auth] own_sessions = true）。",
            "Cette application connecte elle-même ses utilisateurs : son programme de connexion vérifie l'utilisateur et le mot de passe et ouvre une session, et les autres programmes de son Backend ne répondent qu'à une session valide. Le Backend n'accepte aucune connexion d'un fournisseur externe ([auth] own_sessions = true dans backend.toml).",
        ],
    ),
    ("h_trouble", ["IF SOMETHING GOES WRONG", "SI ALGO FALLA", "SE ALGO DER ERRADO", "うまくいかないとき", "出现问题时", "EN CAS DE PROBLÈME"]),
    (
        "trouble",
        [
            "The installer checks everything before it changes anything. If a step fails, it says which one and puts back what it had changed: read the message, fix what it names, and run the installer again. Once installed, it prints where the log is and how to check the service.",
            "El instalador lo comprueba todo antes de cambiar nada. Si un paso falla, dice cuál y deshace lo que había cambiado: lea el mensaje, corrija lo que indica y ejecute el instalador de nuevo. Al terminar, muestra dónde está el registro y cómo comprobar el servicio.",
            "O instalador verifica tudo antes de mudar qualquer coisa. Se uma etapa falhar, ele diz qual e desfaz o que tinha mudado: leia a mensagem, corrija o que ela indica e execute o instalador de novo. Ao terminar, ele mostra onde fica o log e como verificar o serviço.",
            "インストーラーは何かを変更する前にすべてを確認します。途中の手順が失敗した場合は、どの手順かを表示し、変更した内容を元に戻します。メッセージを読んで示された点を直し、もう一度実行してください。インストールが終わると、ログの場所とサービスの確認方法が表示されます。",
            "安装程序在做任何更改之前会先检查所有条件。如果某一步失败，它会指出是哪一步，并恢复已做的更改：请阅读提示，修正其中指出的问题，然后重新运行安装程序。安装完成后，它会显示日志位置以及检查服务的方法。",
            "L'installateur vérifie tout avant de modifier quoi que ce soit. Si une étape échoue, il dit laquelle et rétablit ce qu'il avait modifié : lisez le message, corrigez ce qu'il indique et relancez l'installateur. Une fois l'installation faite, il indique où se trouve le journal et comment vérifier le service.",
        ],
    ),
];

/// The environment variables a Desktop application reads its Backend from (`cobolt_server::client`, documented).
const URL_VARIABLE: &str = "COBOLT_BACKEND_URL";
const TOKEN_VARIABLE: &str = "COBOLT_BACKEND_TOKEN";

fn t(key: &str, lang: Lang) -> &'static str {
    let row = TEXT.iter().find(|(k, _)| *k == key).map(|(_, r)| r).unwrap_or_else(|| panic!("no README text {key}"));
    row[Lang::ALL.iter().position(|l| *l == lang).unwrap_or(0)]
}

/// `text` with each `{}` replaced by the next of `values`.
fn fill(text: &str, values: &[&str]) -> String {
    with_slots(text, |n| values.get(n).copied().unwrap_or("").to_owned())
}

fn os_name(os: TargetOs) -> &'static str {
    match os {
        TargetOs::Linux => "Linux",
        TargetOs::MacOs => "macOS",
        TargetOs::Windows => "Windows",
    }
}

/// The README of the package, CRLF line ends.
pub fn readme(r: &Readme) -> String {
    let l = r.lang;
    let mut out: Vec<String> = Vec::new();
    let title = fill(t("title", l), &[r.project]);
    out.push(title.clone());
    out.push("=".repeat(title.chars().count().max(8)));
    out.push(fill(t("made", l), &[r.version]));
    let app = r.serves.is_app();
    if app {
        out.push(String::new());
        out.push(fill(t("what_app", l), &[r.project]));
    }
    let heading = |out: &mut Vec<String>, key: &str| {
        out.push(String::new());
        out.push(t(key, l).to_owned());
        out.push(String::new());
    };

    heading(&mut out, "h_need");
    out.push(format!("- {}", t("need_admin", l)));
    out.push(format!("- {}", t("need_nginx", l)));
    out.push(format!("- {}", t(if app { "need_name_app" } else { "need_name" }, l)));
    if r.wss {
        out.push(format!("- {}", t(if app { "need_cert_app" } else { "need_cert" }, l)));
    }
    if !r.secrets.is_empty() {
        out.push(format!("- {}", fill(t("need_secrets", l), &[&r.secrets.join(", ")])));
    }

    heading(&mut out, "h_folders");
    out.push(t("folders_intro", l).to_owned());
    out.push(String::new());
    let width = r.folders.iter().map(|f| f.folder.len() + 1).max().unwrap_or(0);
    for f in &r.folders {
        let arch = match f.arch.as_deref() {
            Some("x86_64") => t("arch_x86_64", l),
            Some("aarch64") => t("arch_aarch64", l),
            _ => t("arch_any", l),
        };
        out.push(format!("  {:<width$}   {}, {}", format!("{}/", f.folder), os_name(f.os), arch));
    }

    heading(&mut out, "h_install");
    for f in &r.folders {
        match (f.os, &f.launcher) {
            (TargetOs::MacOs, Some(launcher)) => out.push(fill(t("inst_macos", l), &[&f.folder, launcher])),
            (TargetOs::Windows, Some(launcher)) => out.push(fill(t("inst_windows", l), &[&f.folder, launcher])),
            _ => {
                out.push(fill(t("inst_linux", l), &[&f.folder]));
                out.push(String::new());
                out.push(format!("    bash ./{}", f.script));
                out.push(String::new());
                out.push(t("inst_linux2", l).to_owned());
            }
        }
        out.push(String::new());
    }
    out.push(t(if app { "inst_answers_app" } else { "inst_answers" }, l).to_owned());

    match r.serves {
        Serves::Site => {}
        Serves::Desktop => {
            heading(&mut out, "h_connect");
            out.push(t("connect_desktop", l).to_owned());
            out.push(String::new());
            out.push(format!("    {URL_VARIABLE}=wss://NAME/ws"));
            if !r.own_sessions {
                out.push(String::new());
                out.push(t("connect_token", l).to_owned());
                out.push(String::new());
                out.push(format!("    {TOKEN_VARIABLE}=TOKEN"));
            }
        }
        Serves::Mobile => {
            heading(&mut out, "h_connect");
            out.push(t("connect_mobile", l).to_owned());
        }
    }

    heading(&mut out, "h_update");
    out.push(t("update", l).to_owned());

    heading(&mut out, "h_auto");
    out.push(t("auto_intro", l).to_owned());
    out.push(String::new());
    let (cert_sh, cert_ps) = if r.wss { (" --cert FILE --key FILE", " -Cert FILE -Key FILE") } else { ("", "") };
    let (env_sh, env_ps) = if r.secrets.is_empty() { ("", "") } else { (" --env-file FILE", " -EnvFile FILE") };
    let mut said = std::collections::BTreeSet::new();
    for f in &r.folders {
        let line = if f.os == TargetOs::Windows {
            format!("    powershell -ExecutionPolicy Bypass -File .\\{} -NginxDir <nginx-folder> -InstallDir DIR -ServerName NAME{cert_ps}{env_ps}\n    {}", f.script, t("auto_admin_win", l))
        } else {
            format!("    sudo bash ./{} <nginx-folder> --install-dir DIR --server-name NAME{cert_sh}{env_sh}", f.script)
        };
        // Linux and macOS share the script's name and its command: said once.
        if said.insert(line.clone()) {
            out.extend(line.split('\n').map(str::to_owned));
        }
    }
    out.push(String::new());
    if !r.secrets.is_empty() {
        out.push(fill(t("auto_env", l), &[&r.secrets.join(", ")]));
    }
    out.push(t("auto_help", l).to_owned());

    if !r.missing.is_empty() {
        heading(&mut out, "h_missing");
        for m in &r.missing {
            out.push(format!(
                "- {}",
                match m {
                    Missing::OnlyOn { system, os: TargetOs::MacOs } => fill(t("missing_mac", l), &[system]),
                    Missing::OnlyOn { system, os: TargetOs::Windows } => fill(t("missing_windows", l), &[system]),
                    Missing::OnlyOn { system, os: TargetOs::Linux } => fill(t("missing_linux", l), &[system]),
                    Missing::Failed { system, why } => fill(t("missing_failed", l), &[system, why]),
                }
            ));
        }
    }

    if r.own_sessions {
        heading(&mut out, "h_signin");
        out.push(t("own_sessions", l).to_owned());
    }

    heading(&mut out, "h_trouble");
    out.push(t("trouble", l).to_owned());
    out.push(String::new());
    out.join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_readme_sentence_is_in_six_languages_with_the_same_slots() {
        let mut keys = std::collections::HashSet::new();
        for (key, row) in TEXT {
            assert!(keys.insert(*key), "duplicate key {key}");
            let slots = row[0].matches("{}").count();
            for (i, text) in row.iter().enumerate() {
                assert!(!text.is_empty() && !text.contains('\n'), "{key} language {i}");
                assert_eq!(text.matches("{}").count(), slots, "{key} language {i} has another number of {{}}");
                assert!(!text.to_ascii_lowercase().contains("cobolt"), "{key} language {i} names a build-only crate");
            }
        }
        println!("README: {} sentences x 6 languages, same slots in each", TEXT.len());
    }

    fn folder(word: &str, os: TargetOs, arch: Option<&str>) -> ReadmeFolder {
        let ext = if os == TargetOs::Windows { "ps1" } else { "sh" };
        let launcher = match os {
            TargetOs::MacOs => Some("PowerOficina-install.command".to_owned()),
            TargetOs::Windows => Some("PowerOficina-install.cmd".to_owned()),
            TargetOs::Linux => None,
        };
        ReadmeFolder { folder: word.into(), os, arch: arch.map(str::to_owned), script: format!("PowerOficina-install.{ext}"), launcher }
    }

    /// Spec 118 AC7 (R11): in every language, the README names every folder, the launcher or the command of each, the
    /// certificate and the secrets when they apply, the unattended command of each kind of script, and each system left out.
    #[test]
    fn the_readme_says_everything_the_person_installing_needs_in_every_language() {
        let started = std::time::Instant::now();
        let secrets = vec!["CRM_TOKEN".to_owned(), "COOKIE_KEY".to_owned()];
        let mut checks = 0;
        for lang in Lang::ALL {
            let r = Readme {
                project: "Power Oficina",
                version: "2.1.89",
                lang,
                folders: vec![folder("macos-aarch64", TargetOs::MacOs, Some("aarch64")), folder("linux-x86_64", TargetOs::Linux, Some("x86_64"))],
                missing: vec![
                    Missing::OnlyOn { system: "windows-x86_64".into(), os: TargetOs::Windows },
                    Missing::Failed { system: "linux-aarch64".into(), why: "the runner could not be downloaded".into() },
                ],
                wss: true,
                secrets: &secrets,
                own_sessions: lang == Lang::Pt,
                serves: Serves::Site,
            };
            let text = readme(&r);
            for must in [
                "Power Oficina",
                "2.1.89",
                "CRM_TOKEN, COOKIE_KEY",
                "macos-aarch64/",
                "linux-x86_64/",
                "PowerOficina-install.command",
                "    bash ./PowerOficina-install.sh",
                "    sudo bash ./PowerOficina-install.sh <nginx-folder> --install-dir DIR --server-name NAME --cert FILE --key FILE --env-file FILE",
                "windows-x86_64",
                "linux-aarch64",
                "the runner could not be downloaded",
                "NAME=value",
                "--help",
                t("need_cert", lang),
                t("need_name", lang),
                t("h_missing", lang),
                t("arch_aarch64", lang),
            ] {
                assert!(text.contains(must), "{lang:?}: {must} in\n{text}");
                checks += 1;
            }
            assert!(!text.contains("{}") && !text.contains("powershell"), "{lang:?}: no slot left, no Windows command without a Windows folder");
            // Spec 121: the sign-in section only when the application checks its own sessions.
            assert_eq!(text.contains(t("own_sessions", lang)) && text.contains(t("h_signin", lang)), lang == Lang::Pt, "{lang:?}: the sign-in section");
            assert!(t("own_sessions", lang).contains("own_sessions = true"), "{lang:?}: names the setting");
            assert!(text.contains("\r\n") && !text.replace("\r\n", "").contains('\n'), "{lang:?}: CRLF line ends only");
            assert_eq!(text.matches("sudo bash ./PowerOficina-install.sh").count(), 1, "{lang:?}: the macOS and Linux command is said once");
            checks += 3;
        }

        // A package with no Backend: the three systems, any processor, no certificate, no secret, nothing left out.
        let site = Readme {
            project: "Site",
            version: "2.1.89",
            lang: Lang::En,
            folders: vec![folder("linux", TargetOs::Linux, None), folder("macos", TargetOs::MacOs, None), folder("windows", TargetOs::Windows, None)],
            missing: vec![],
            wss: false,
            secrets: &[],
            own_sessions: false,
            serves: Serves::Site,
        };
        let text = readme(&site);
        for must in ["windows/", "PowerOficina-install.cmd", "powershell -ExecutionPolicy Bypass -File .\\PowerOficina-install.ps1 -NginxDir <nginx-folder> -InstallDir DIR -ServerName NAME\r\n", "any processor"] {
            assert!(text.contains(must), "{must} in\n{text}");
            checks += 1;
        }
        for never in ["PEM", "NAME=value", "--cert", "NOT IN THIS PACKAGE"] {
            assert!(!text.contains(never), "{never} is not in a site-only README:\n{text}");
            checks += 1;
        }
        // A package of an application's Backend: what it is, how the application reaches it, and nothing of a site.
        for lang in Lang::ALL {
            for (serves, own) in [(Serves::Desktop, false), (Serves::Desktop, true), (Serves::Mobile, false)] {
                let text = readme(&Readme { lang, wss: true, serves, own_sessions: own, ..site.clone() });
                let desktop = serves == Serves::Desktop;
                for (what, want) in [
                    (fill(t("what_app", lang), &["Site"]), true),
                    (t("need_name_app", lang).to_owned(), true),
                    (t("need_cert_app", lang).to_owned(), true),
                    (t("inst_answers_app", lang).to_owned(), true),
                    (t("h_connect", lang).to_owned(), true),
                    ("    COBOLT_BACKEND_URL=wss://NAME/ws".to_owned(), desktop),
                    ("    COBOLT_BACKEND_TOKEN=TOKEN".to_owned(), desktop && !own),
                    (t("connect_mobile", lang).to_owned(), !desktop),
                    (t("need_name", lang).to_owned(), false),
                    (t("need_cert", lang).to_owned(), false),
                    (t("inst_answers", lang).to_owned(), false),
                ] {
                    assert_eq!(text.contains(&what), want, "{lang:?} {serves:?}: {what} in\n{text}");
                    checks += 1;
                }
            }
        }
        println!("README: {checks} checks across 6 languages and a site-only package, 0 failed, {} ms", started.elapsed().as_millis());
    }
}
